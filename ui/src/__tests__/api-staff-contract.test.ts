// ── IPC contract tests for staff.ts (ADR #35 D6 / spec 0049) ───────
//
// Pins the staff wire shape: the scoped commands carry sessionToken + args,
// the create/edit args carry the 17 ADR #35 D6 profile fields, and the
// StaffMemberDto / ProfileViewDto shapes include the masked national id and
// the incomplete-profile flag. A future refactor that drops a field or
// renames a command breaks these tests deliberately.

import { describe, it, expect, vi, beforeEach } from 'vitest';

const { mockInvoke } = vi.hoisted(() => ({
  mockInvoke: vi.fn(),
}));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string, args?: Record<string, unknown>) => mockInvoke(cmd, args),
}));

import {
  listStaffScoped,
  createStaffScoped,
  updateStaffScoped,
  getStaffProfileScoped,
  listRolesScoped,
  checkUsername,
  hasUsers,
  bootstrapOwner,
  createSession,
  switchOrganization,
  refreshPickerTicket,
  destroySession,
  clearAvatarScoped,
  type AssignmentArgs,
} from '@/api/staff';

const completeProfile = {
  date_of_birth: '1990-05-14',
  phone: '+14155550123',
  national_id_type: 'ssn',
  national_id: '123456789',
  email: 'alice@example.com',
  monthly_take_home_minor: 5_000_000,
  emergency_contact_name: 'Bob',
  emergency_contact_phone: '+14155550987',
};

/** A scoped assignment fixture (ADR #35 D5 / spec 0048) — org-wide resource
 * axis omitted, pinning the fields' optionality for pre-ADR-47 callers. */
const scopedAssignment: AssignmentArgs = {
  scope_mode: 'scoped',
  branches_all: false,
  branch_ids: ['store-a', 'store-b'],
  workspaces_all: false,
  workspace_keys: ['retail-pos'],
};

/** The global fallback a legacy DTO carries (ADR #47 shape). */
const globalAssignment = {
  scope_mode: 'global',
  branches_all: true,
  branch_ids: [],
  workspaces_all: true,
  workspace_keys: [],
  scope_type: 'organization',
  scope_id: null,
};

/** StaffMemberDto mock with the ADR #35 D5 assignment shape. */
const staffMemberDto = {
  id: 'u-1',
  username: 'alice',
  display_name: 'Alice',
  role_id: 'role-staff',
  role_name: 'Staff',
  is_active: true,
  national_id_masked: '*****6789',
  is_profile_complete: true,
  assignment: globalAssignment,
};

describe('staff.ts scoped IPC contract (ADR #35 D6 profile fields)', () => {
  beforeEach(() => mockInvoke.mockReset());

  it('createStaffScoped sends the 9 required + optional profile fields', async () => {
    mockInvoke.mockResolvedValue(staffMemberDto);
    await createStaffScoped('session-1', {
      username: 'alice',
      pin: '1234',
      display_name: 'Alice',
      role_id: 'role-staff',
      profile: {
        ...completeProfile,
        job_title: 'Cashier',
        notes: 'Hired 2026',
      },
    });
    expect(mockInvoke).toHaveBeenCalledWith('create_staff_scoped', {
      sessionToken: 'session-1',
      args: {
        username: 'alice',
        pin: '1234',
        display_name: 'Alice',
        role_id: 'role-staff',
        profile: {
          ...completeProfile,
          job_title: 'Cashier',
          notes: 'Hired 2026',
        },
      },
    });
  });

  it('updateStaffScoped sends the profile fields and omits undefined ones', async () => {
    mockInvoke.mockResolvedValue(staffMemberDto);
    await updateStaffScoped('session-1', {
      id: 'u-1',
      username: 'alice',
      display_name: 'Alice Updated',
      role_id: 'role-staff',
      is_active: true,
      profile: { ...completeProfile, email: 'alice.new@example.com' },
    });
    expect(mockInvoke).toHaveBeenCalledWith('update_staff_scoped', {
      sessionToken: 'session-1',
      args: {
        id: 'u-1',
        username: 'alice',
        display_name: 'Alice Updated',
        role_id: 'role-staff',
        is_active: true,
        profile: { ...completeProfile, email: 'alice.new@example.com' },
      },
    });
  });

  it('updateStaffScoped carries the ADR #47 resource axis on the assignment', async () => {
    // The assignment-creation slice: binding a manager to one location is a
    // first-class wire shape — scope_type + scope_id ride the assignment.
    mockInvoke.mockResolvedValue(staffMemberDto);
    await updateStaffScoped('session-1', {
      id: 'u-1',
      username: 'alice',
      display_name: 'Alice',
      role_id: 'role-manager',
      is_active: true,
      assignment: {
        scope_mode: 'global',
        branches_all: true,
        branch_ids: [],
        workspaces_all: true,
        workspace_keys: [],
        scope_type: 'location',
        scope_id: 'loc-a',
      },
    });
    expect(mockInvoke).toHaveBeenCalledWith('update_staff_scoped', {
      sessionToken: 'session-1',
      args: {
        id: 'u-1',
        username: 'alice',
        display_name: 'Alice',
        role_id: 'role-manager',
        is_active: true,
        assignment: {
          scope_mode: 'global',
          branches_all: true,
          branch_ids: [],
          workspaces_all: true,
          workspace_keys: [],
          scope_type: 'location',
          scope_id: 'loc-a',
        },
      },
    });
  });

  it('getStaffProfileScoped invokes get_staff_profile_scoped with sessionToken + userId', async () => {
    mockInvoke.mockResolvedValue({
      user_id: 'u-1',
      username: 'alice',
      display_name: 'Alice',
      date_of_birth: '1990-05-14',
      phone: '+14155550123',
      national_id_type: 'ssn',
      national_id: '123456789',
      national_id_masked: '*****6789',
      email: 'alice@example.com',
      monthly_take_home_minor: 5_000_000,
      emergency_contact_name: 'Bob',
      emergency_contact_phone: '+14155550987',
      job_title: '',
      notes: '',
      is_complete: true,
    });
    await getStaffProfileScoped('session-1', 'u-1');
    expect(mockInvoke).toHaveBeenCalledWith('get_staff_profile_scoped', {
      sessionToken: 'session-1',
      userId: 'u-1',
    });
  });

  it('listStaffScoped keeps its sessionToken + no-args shape', async () => {
    mockInvoke.mockResolvedValue([]);
    await listStaffScoped('session-1');
    expect(mockInvoke).toHaveBeenCalledWith('list_staff_scoped', {
      sessionToken: 'session-1',
    });
  });

  it('listRolesScoped keeps its sessionToken + no-args shape and returns granted keys', async () => {
    mockInvoke.mockResolvedValue([
      { id: 'role-manager', name: 'Manager', description: 'M', permissions: ['analytics:view'] },
    ]);
    const roles = await listRolesScoped('session-1');
    expect(mockInvoke).toHaveBeenCalledWith('list_roles_scoped', {
      sessionToken: 'session-1',
    });
    expect(roles[0]!.permissions).toEqual(['analytics:view']);
  });

  it('updateStaffScoped sends the assignment scope (ADR #35 D5 / 0048)', async () => {
    mockInvoke.mockResolvedValue(staffMemberDto);
    await updateStaffScoped('session-1', {
      id: 'u-1',
      username: 'alice',
      display_name: 'Alice',
      role_id: 'role-staff',
      is_active: true,
      assignment: { ...scopedAssignment },
    });
    expect(mockInvoke).toHaveBeenCalledWith('update_staff_scoped', {
      sessionToken: 'session-1',
      args: {
        id: 'u-1',
        username: 'alice',
        display_name: 'Alice',
        role_id: 'role-staff',
        is_active: true,
        assignment: { ...scopedAssignment },
      },
    });
  });

  it('createStaffScoped can carry the assignment scope too', async () => {
    mockInvoke.mockResolvedValue(staffMemberDto);
    await createStaffScoped('session-1', {
      username: 'alice',
      pin: '1234',
      display_name: 'Alice',
      role_id: 'role-staff',
      profile: completeProfile,
      assignment: { ...scopedAssignment },
    });
    expect(mockInvoke).toHaveBeenCalledWith('create_staff_scoped', {
      sessionToken: 'session-1',
      args: {
        username: 'alice',
        pin: '1234',
        display_name: 'Alice',
        role_id: 'role-staff',
        profile: completeProfile,
        assignment: { ...scopedAssignment },
      },
    });
  });

  // Payroll and identity are not editable from this page (spec 0049 / ADR #35
  // D6): the edit payload carries only what the caller supplied, so an omitted
  // pay or national id is ABSENT from the wire. The backend reads absence as
  // "leave the stored value alone" — sending a null-ish placeholder instead
  // would wipe a document or an amount the caller was never shown.
  it('updateStaffScoped omits withheld payroll and identity instead of blanking them', async () => {
    mockInvoke.mockResolvedValue(staffMemberDto);
    await updateStaffScoped('session-1', {
      id: 'u-1',
      username: 'alice',
      display_name: 'Alice',
      role_id: 'role-staff',
      is_active: true,
      profile: {
        date_of_birth: '1990-05-14',
        phone: '+14155550123',
        national_id_type: 'ssn',
        email: 'alice@example.com',
        emergency_contact_name: 'Bob',
        emergency_contact_phone: '+14155550987',
      },
    });
    const call = mockInvoke.mock.calls.find((c: unknown[]) => c[0] === 'update_staff_scoped');
    const profile = (call?.[1] as { args: { profile: Record<string, unknown> } }).args.profile;
    expect(profile).not.toHaveProperty('national_id');
    expect(profile).not.toHaveProperty('tax_id');
    expect(profile).not.toHaveProperty('monthly_take_home_minor');
    expect(profile).toHaveProperty('date_of_birth', '1990-05-14');
  });

  // ── Auth and session doors ───────────────────────────────────
  //
  // These five run before any staff screen exists (login, first-run setup,
  // workspace switch), so no component test reaches them.

  it('checkUsername → staff_check_username with the args payload', async () => {
    // STAFF-06: the answer is always { proceed: true }; the wrapper must not
    // add its own enumeration by branching on the name.
    mockInvoke.mockResolvedValue({ proceed: true });
    await expect(checkUsername({ username: 'alice' })).resolves.toEqual({ proceed: true });
    expect(mockInvoke).toHaveBeenCalledWith('staff_check_username', { args: { username: 'alice' } });
  });

  it('hasUsers → has_users (no args) and reports the pre-auth flag', async () => {
    mockInvoke.mockResolvedValue({ hasUsers: true });
    await expect(hasUsers()).resolves.toEqual({ hasUsers: true });
    expect(mockInvoke).toHaveBeenCalledWith('has_users', undefined);
  });

  it('bootstrapOwner → bootstrap_owner with the first-owner args', async () => {
    const args = { username: 'owner', pin: '9876', display_name: 'Owner', org_name: 'Toko Budi' };
    mockInvoke.mockResolvedValue({ session: { token: 'tok-1' }, user: { id: 'u-1' } });
    await bootstrapOwner(args);
    expect(mockInvoke).toHaveBeenCalledWith('bootstrap_owner', { args });
  });

  it('createSession → create_session with the seven session claims', async () => {
    // Every field here is snake_case on the wire, and type_key / terminal_id are
    // CLAIMS the backend re-validates against the instance row and the terminal
    // binding — a camelCase payload would arrive as a missing-field error.
    const args = {
      user_id: 'u-1',
      role_id: 'role-owner',
      store_id: 'store-1',
      instance_id: 'inst-1',
      type_key: 'retail-pos',
      terminal_id: 'term-1',
      picker_ticket: 'ticket-1',
    };
    mockInvoke.mockResolvedValue({ session_token: 'sess-1', context: { user_id: 'u-1' } });
    const result = await createSession(args);
    expect(mockInvoke).toHaveBeenCalledWith('create_session', { args });
    expect(result.session_token).toBe('sess-1');
  });

  it('switchOrganization → switch_organization with token, org and PIN', async () => {
    // The PIN is positional here, not inside an args object: a wrong shape
    // would send the PIN as the org id and re-derive authority for the wrong entity.
    mockInvoke.mockResolvedValue({ session_token: 'sess-2', context: { user_id: 'u-1' } });
    await switchOrganization({ sessionToken: 'sess-1', orgId: 'org-2', pin: '1234' });
    expect(mockInvoke).toHaveBeenCalledWith('switch_organization', {
      sessionToken: 'sess-1',
      orgId: 'org-2',
      pin: '1234',
    });
  });

  it('refreshPickerTicket → refresh_picker_ticket with the session token', async () => {
    mockInvoke.mockResolvedValue({ picker_ticket: 'ticket-2' });
    const result = await refreshPickerTicket('sess-1');
    expect(mockInvoke).toHaveBeenCalledWith('refresh_picker_ticket', { sessionToken: 'sess-1' });
    expect(result.picker_ticket).toBe('ticket-2');
  });

  it('destroySession → destroy_session and normalises the null answer to void', async () => {
    mockInvoke.mockResolvedValue(null);
    await expect(destroySession('sess-1')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenCalledWith('destroy_session', { sessionToken: 'sess-1' });
  });

  it('clearAvatarScoped → clear_avatar_scoped with token + userId and resolves to void', async () => {
    mockInvoke.mockResolvedValue(null);
    await expect(clearAvatarScoped('sess-1', 'u-1')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenCalledWith('clear_avatar_scoped', {
      sessionToken: 'sess-1',
      userId: 'u-1',
    });
  });

  it('listStaffScoped resolves a DTO carrying the assignment shape', async () => {
    mockInvoke.mockResolvedValue([staffMemberDto]);
    const staff = await listStaffScoped('session-1');
    expect(staff[0]?.assignment).toEqual({
      scope_mode: 'global',
      branches_all: true,
      branch_ids: [],
      workspaces_all: true,
      workspace_keys: [],
      scope_type: 'organization',
      scope_id: null,
    });
  });
});
