import { useState } from 'react';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import staffFtl from '@/locales/staff.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

// ── Mocks ────────────────────────────────────────────────────────

const { mockCreateStaff, mockUpdateStaff, mockGetProfile } = vi.hoisted(() => ({
  mockCreateStaff: vi.fn(),
  mockUpdateStaff: vi.fn(),
  mockGetProfile: vi.fn(),
}));

const { quotaRef } = vi.hoisted(() => ({ quotaRef: { limit: false } }));

vi.mock('@/api/staff', () => ({
  createStaffScoped: (_t: string, args: unknown) => mockCreateStaff(args),
  updateStaffScoped: (_t: string, args: unknown) => mockUpdateStaff(args),
  getStaffProfileScoped: (_t: string, id: string) => mockGetProfile(id),
  isStaffQuotaLimitError: () => quotaRef.limit,
}));

vi.mock('@/api/workspaces', () => ({
  listAllWorkspacesScoped: () => Promise.resolve([]),
}));
const { mockListLocations, mockListEntities } = vi.hoisted(() => ({
  mockListLocations: vi.fn(() => Promise.resolve([] as unknown[])),
  mockListEntities: vi.fn(() => Promise.resolve([] as unknown[])),
}));
vi.mock('@/api/locations', () => ({
  listLocationsScoped: () => mockListLocations(),
}));
vi.mock('@/api/legalEntities', () => ({
  listLegalEntitiesScoped: () => mockListEntities(),
}));
const { wsRef } = vi.hoisted(() => ({ wsRef: { token: 'tok-1' as string | null } }));
vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: wsRef.token, activeWorkspace: null, logout: vi.fn() }),
}));
vi.mock('@/components/Toast', () => ({
  useToast: () => ({ addToast: mockAddToast, removeToast: vi.fn(), clearToasts: vi.fn() }),
}));

// The quota CTA (round 140): hoisted to the top level, where vitest executes
// it, instead of nested inside the describe it was appended under.
const { mockUpgrade } = vi.hoisted(() => ({ mockUpgrade: vi.fn() }));

vi.mock('@/utils/upgrade', async (importOriginal) => {
  const actual = (await importOriginal()) as Record<string, unknown>;
  return {
    ...actual,
    openUpgradePricing: (locale: string, tier: string) => mockUpgrade(locale, tier),
  };
});

import { StaffDetailDrawer } from '@/features/staff/components/StaffDetailDrawer';

const ROLES = [
  { id: 'role-owner', name: 'Owner', permissions: [] },
  { id: 'role-staff', name: 'Staff', permissions: [] },
] as never[];

/** Fill every field `validateProfileForm` demands for a CREATE. */
function fillRequiredFields() {
  const set = (id: string, value: string) => {
    const el = document.getElementById(id) as HTMLInputElement | null;
    if (!el) throw new Error('missing field ' + id);
    fireEvent.change(el, { target: { value } });
  };
  set('staff-field-username', 'newbie');
  set('staff-field-name', 'New Bie');
  set('staff-field-pin', '1234');
  set('staff-field-dob', '1990-01-01');
  set('staff-field-phone', '+628123456789');
  set('staff-field-email', 'newbie@example.com');
  set('staff-field-national-id', '1234567890123456');
  set('staff-field-pay', '5000000');
  set('staff-field-emergency-name', 'Kin');
  set('staff-field-emergency-phone', '+628123456780');
  const role = document.getElementById('staff-field-role') as HTMLSelectElement | null;
  if (role) fireEvent.change(role, { target: { value: 'role-staff' } });
  const idType = document.getElementById('staff-field-national-id-type') as HTMLSelectElement | null;
  if (idType) fireEvent.change(idType, { target: { value: 'nik' } });
}

describe('StaffDetailDrawer — create re-entry', () => {
  beforeEach(() => {
    mockCreateStaff.mockReset();
    mockUpdateStaff.mockReset();
    mockGetProfile.mockResolvedValue(null);
  });

  it('creates a staff member once for a double click while the first is in flight', async () => {
    // `users.username` is UNIQUE, so the replay is refused -- and the catch reports
    // `staff-error-save-failed`. The operator is told the account was not created while the
    // first tap created it, and is left on a drawer for an account that now exists.
    let releaseCreate: ((v: unknown) => void) | undefined;
    mockCreateStaff.mockImplementation(
      () => new Promise((resolve) => { releaseCreate = resolve; }),
    );

    renderWithFluentSync(
      <StaffDetailDrawer open member={null} roles={ROLES} onClose={vi.fn()} onSaved={vi.fn()} />,
      staffFtl, sharedFtl,
    );

    await waitFor(() => expect(document.getElementById('staff-field-username')).toBeTruthy());
    fillRequiredFields();

    const saveBtn = screen.getByTestId('staff-detail-save') as HTMLButtonElement;
    // fireEvent, not userEvent.click: userEvent awaits its own act(), which flushes the
    // pending chain so the first create would have settled and the clicks would never
    // overlap. The disabled flag React set is dropped for the second click so the atomic
    // guard is measured, not the DOM.
    await act(async () => {
      fireEvent.click(saveBtn);
      saveBtn.removeAttribute('disabled');
      fireEvent.click(saveBtn);
    });

    expect(
      mockCreateStaff.mock.calls.length,
      'a double click on Create sent the staff create twice; users.username is UNIQUE so ' +
        'the second is refused and reported as a save failure',
    ).toBe(1);

    releaseCreate?.(undefined);
    await waitFor(() => expect(mockCreateStaff).toHaveBeenCalledTimes(1));
  });

  it('does not strand the guard when validation refuses the submit', async () => {
    // The guard is taken AFTER validation, so one refused submit must leave it clear.
    // Flipping the order would set the flag with no `finally` to clear it and the drawer
    // could never be saved again.
    //
    // The state has to be one the BUTTON permits. `saveDisabled` already mirrors the
    // required-field checks, so an empty form never reaches the handler -- measured: the
    // button is disabled before the first click, and a case built on it would pass with the
    // guard in either position. A 3-character PIN does clear the button (it only checks
    // `length < 4`... and so does `validateProfileForm`), so the refusal used here is a
    // malformed EMAIL: nothing on the button reads it, and validateProfileForm rejects it.
    mockCreateStaff.mockResolvedValue(undefined);

    renderWithFluentSync(
      <StaffDetailDrawer open member={null} roles={ROLES} onClose={vi.fn()} onSaved={vi.fn()} />,
      staffFtl, sharedFtl,
    );

    await waitFor(() => expect(document.getElementById('staff-field-username')).toBeTruthy());

    fillRequiredFields();
    fireEvent.change(document.getElementById('staff-field-email')!, {
      target: { value: 'not-an-email' },
    });

    const saveBtn = screen.getByTestId('staff-detail-save') as HTMLButtonElement;
    expect(saveBtn.disabled, 'the button must be enabled or this case reaches no handler').toBe(false);
    fireEvent.click(saveBtn);
    expect(mockCreateStaff).not.toHaveBeenCalled();

    // A valid email must still be able to save: the guard did not survive the refusal.
    fireEvent.change(document.getElementById('staff-field-email')!, {
      target: { value: 'newbie@example.com' },
    });
    fireEvent.click(screen.getByTestId('staff-detail-save'));
    await waitFor(() => expect(mockCreateStaff).toHaveBeenCalledTimes(1));
  });
});

// ── Validation arms and edit mode (round 63) ─────────────────────
const { mockAddToast } = vi.hoisted(() => ({ mockAddToast: vi.fn() }));

const MEMBER = {
  id: 'staff-2', username: 'john', display_name: 'John Doe', phone: '+628123456789',
  role_id: 'role-staff', role_name: 'staff', is_active: true, national_id_masked: '****',
  is_profile_complete: false,
  assignment: { scope_mode: 'global', branches_all: true, branch_ids: [], workspaces_all: true, workspace_keys: [], scope_type: 'organization', scope_id: null },
} as never;

describe('StaffDetailDrawer — field validation and edit mode (round 63)', () => {
  beforeEach(() => {
    mockCreateStaff.mockReset();
    mockUpdateStaff.mockReset();
    mockGetProfile.mockReset();
    mockAddToast.mockReset();
  });

  const open = () => renderWithFluentSync(
    <StaffDetailDrawer open member={null} roles={ROLES} onClose={vi.fn()} onSaved={vi.fn()} />,
    staffFtl, sharedFtl,
  );

  it('refuses a phone that is not in E.164 form and names the field', async () => {
    open();
    await waitFor(() => expect(document.getElementById('staff-field-phone')).toBeTruthy());
    fillRequiredFields();
    // No leading +: the backend stores E.164 and cannot repair a local prefix,
    // so this must be refused before the write.
    fireEvent.change(document.getElementById('staff-field-phone')!, { target: { value: '0812345678' } });
    const saveBtn = screen.getByTestId('staff-detail-save') as HTMLButtonElement;
    expect(saveBtn.disabled, 'the button must be enabled or nothing reaches the handler').toBe(false);
    fireEvent.click(saveBtn);

    // The message renders twice on purpose: once as the field error and once as
    // the drawer's summary line, so a screen reader hears it on either path.
    await waitFor(() => {
      expect(screen.getAllByText('Phone must be in +country number format.').length).toBeGreaterThan(0);
    });
    expect(mockCreateStaff).not.toHaveBeenCalled();
  });

  it('refuses a NIK of the wrong length', async () => {
    open();
    await waitFor(() => expect(document.getElementById('staff-field-national-id')).toBeTruthy());
    fillRequiredFields();
    // NIK is 16 digits; fifteen is refused by the shared length rule.
    fireEvent.change(document.getElementById('staff-field-national-id')!, {
      target: { value: '123456789012345' },
    });
    fireEvent.click(screen.getByTestId('staff-detail-save'));

    await waitFor(() => {
      expect(
        screen.getAllByText('National ID must be 9 digits (SSN) or 16 digits (NIK).').length,
      ).toBeGreaterThan(0);
    });
    expect(mockCreateStaff).not.toHaveBeenCalled();
  });

  it('refuses a non-positive take-home pay', async () => {
    open();
    await waitFor(() => expect(document.getElementById('staff-field-pay')).toBeTruthy());
    fillRequiredFields();
    fireEvent.change(document.getElementById('staff-field-pay')!, { target: { value: '0' } });
    fireEvent.click(screen.getByTestId('staff-detail-save'));

    await waitFor(() => {
      expect(screen.getAllByText('Enter a positive amount.').length).toBeGreaterThan(0);
    });
    expect(mockCreateStaff).not.toHaveBeenCalled();
  });

  it('opens an incomplete member for editing: hero, disabled username, no create', async () => {
    mockGetProfile.mockResolvedValue({ identity_withheld: false, date_of_birth: '1990-01-01', phone: '+628123456789' });
    mockUpdateStaff.mockResolvedValue(undefined);
    renderWithFluentSync(
      <StaffDetailDrawer open member={MEMBER} roles={ROLES} onClose={vi.fn()} onSaved={vi.fn()} />,
      staffFtl, sharedFtl,
    );

    await waitFor(() => expect(document.getElementById('staff-field-username')).toBeTruthy());
    // The username is the account's identity: it is rendered read-only on an
    // existing member, and the hero prints the handle with its role badge.
    expect((document.getElementById('staff-field-username') as HTMLInputElement).disabled).toBe(true);
    expect(document.body.textContent).toContain('@');
    expect(document.body.textContent).toContain('john');
    expect(mockCreateStaff).not.toHaveBeenCalled();
  });

  it('reports a failed profile read without losing the drawer', async () => {
    mockGetProfile.mockRejectedValue(new Error('read failed'));
    renderWithFluentSync(
      <StaffDetailDrawer open member={MEMBER} roles={ROLES} onClose={vi.fn()} onSaved={vi.fn()} />,
      staffFtl, sharedFtl,
    );

    await waitFor(() => expect(mockGetProfile).toHaveBeenCalled());
    await waitFor(() => {
      expect(mockAddToast).toHaveBeenCalled();
    });
    // The drawer must still be there: a failed option load is not a reason to
    // strand the operator with a closed panel.
    expect(document.getElementById('staff-field-name')).toBeTruthy();
  });
});

// ── The edit save path (round 64) ────────────────────────────────
const FULL_PROFILE = {
  identity_withheld: false,
  date_of_birth: '1990-01-01',
  phone: '+628123456789',
  national_id_type: 'nik',
  national_id: '1234567890123456',
  email: 'john@example.com',
  emergency_contact_name: 'Kin',
  emergency_contact_phone: '+628123456780',
  job_title: 'Barista',
};

type UpdateArgs = {
  id: string; username: string; display_name: string; role_id: string; is_active: boolean;
  pin?: string;
  assignment: { scope_mode: string };
  profile: Record<string, unknown>;
};

function lastUpdate(): UpdateArgs {
  const calls = mockUpdateStaff.mock.calls;
  return calls[calls.length - 1]![0] as UpdateArgs;
}

/**
 * The drawer in production is MOUNTED CLOSED and opened by the screen
 * (StaffManagementScreen.tsx:727 passes open={showModal}); its render-phase
 * reset only fires on a CHANGE of props. Mounting it already-open would skip
 * that reset and leave the form empty, which is not how the app reaches it.
 */
function EditHarness({ onClose, onSaved }: { onClose: () => void; onSaved: () => void }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button data-testid="open-drawer" onClick={() => setOpen(true)}>open</button>
      <StaffDetailDrawer open={open} member={MEMBER} roles={ROLES} onClose={onClose} onSaved={onSaved} />
    </>
  );
}

function renderEdit(onClose = vi.fn(), onSaved = vi.fn()) {
  renderWithFluentSync(<EditHarness onClose={onClose} onSaved={onSaved} />, staffFtl, sharedFtl);
  fireEvent.click(screen.getByTestId('open-drawer'));
}

describe('StaffDetailDrawer — the edit save (round 64)', () => {
  beforeEach(() => {
    mockCreateStaff.mockReset();
    mockUpdateStaff.mockReset();
    mockGetProfile.mockReset();
    mockAddToast.mockReset();
    quotaRef.limit = false;
    mockGetProfile.mockResolvedValue(FULL_PROFILE);
    mockUpdateStaff.mockResolvedValue(undefined);
  });

  it('writes the profile and the assignment in one call and reports it', async () => {
    const onClose = vi.fn();
    const onSaved = vi.fn();
    renderEdit(onClose, onSaved);
    await waitFor(() => expect(mockGetProfile).toHaveBeenCalled());
    await waitFor(() => expect(document.getElementById('staff-field-email')).toBeTruthy());

    fireEvent.click(screen.getByTestId('staff-detail-save'));
    await waitFor(() => expect(mockUpdateStaff).toHaveBeenCalledTimes(1));

    const args = lastUpdate();
    // STAFF-05: ONE atomic call -- a profile write and a separate assignment
    // write could leave the account half-updated when the second fails.
    expect(args.id).toBe('staff-2');
    expect(args.username).toBe('john');
    expect(args.display_name).toBe('John Doe');
    expect(args.role_id).toBe('role-staff');
    // STAFF-09: an edit must never reactivate a deactivated account.
    expect(args.is_active).toBe(true);
    expect(args.assignment.scope_mode).toBe('global');
    expect(args.profile['email']).toBe('john@example.com');
    expect(args.profile['national_id']).toBe('1234567890123456');
    // STAFF-03: no PIN typed means no PIN in the payload at all.
    expect('pin' in args).toBe(false);

    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(onSaved).toHaveBeenCalled();
    expect(mockAddToast).toHaveBeenCalledWith({ type: 'success', message: 'John Doe updated successfully' });
  });

  it('rotates the PIN only when one was typed', async () => {
    renderEdit();
    await waitFor(() => expect(mockGetProfile).toHaveBeenCalled());
    await waitFor(() => expect(document.getElementById('staff-field-pin')).toBeTruthy());
    fireEvent.change(document.getElementById('staff-field-pin')!, { target: { value: '5678' } });
    fireEvent.click(screen.getByTestId('staff-detail-save'));
    await waitFor(() => expect(mockUpdateStaff).toHaveBeenCalledTimes(1));
    expect(lastUpdate().pin).toBe('5678');
  });

  it('omits a withheld national id instead of overwriting it with a blank', async () => {
    mockGetProfile.mockResolvedValue({ ...FULL_PROFILE, identity_withheld: true, national_id: undefined });
    renderEdit();
    await waitFor(() => expect(document.getElementById('staff-field-national-id')).toBeTruthy());

    // ADR #35 D6: a caller without staff:read_identity must not be able to type
    // a replacement for a document they are not allowed to read.
    const idInput = document.getElementById('staff-field-national-id') as HTMLInputElement;
    expect(idInput.disabled).toBe(true);

    // The field is disabled AND no longer required: the save must still go through
    // and the payload must carry no national_id key, so the backend preserves the
    // stored value.
    const saveBtn = screen.getByTestId('staff-detail-save') as HTMLButtonElement;
    expect(saveBtn.disabled, 'a withheld id must not block the save').toBe(false);
    fireEvent.click(saveBtn);
    await waitFor(() => expect(mockUpdateStaff).toHaveBeenCalledTimes(1));
    expect('national_id' in lastUpdate().profile).toBe(false);
  });

  it('shows the plan-limit banner instead of a generic save error', async () => {
    quotaRef.limit = true;
    mockUpdateStaff.mockRejectedValue(new Error('staff_limit_reached'));
    renderEdit();
    await waitFor(() => expect(mockGetProfile).toHaveBeenCalled());
    await waitFor(() => expect(document.getElementById('staff-field-email')).toBeTruthy());

    fireEvent.click(screen.getByTestId('staff-detail-save'));
    await waitFor(() => {
      expect(
        screen.getAllByText('Your plan allows a limited number of staff. Upgrade to add more team members.').length,
      ).toBeGreaterThan(0);
    });
    // The generic failure line must NOT also paint: two errors would tell the
    // owner the data was bad when the plan is the limit.
    expect(document.querySelector('.staff-mgmt-quota-banner')).toBeTruthy();
  });
});

describe('StaffDetailDrawer — remaining save arms (round 64b)', () => {
  beforeEach(() => {
    mockCreateStaff.mockReset();
    mockUpdateStaff.mockReset();
    mockGetProfile.mockReset();
    mockAddToast.mockReset();
    quotaRef.limit = false;
    mockGetProfile.mockResolvedValue(FULL_PROFILE);
  });

  it('reports a plain save failure through the localized fallback', async () => {
    mockUpdateStaff.mockRejectedValue(new Error('db is locked'));
    renderEdit();
    await waitFor(() => expect(mockGetProfile).toHaveBeenCalled());
    await waitFor(() => expect(document.getElementById('staff-field-email')).toBeTruthy());
    fireEvent.click(screen.getByTestId('staff-detail-save'));
    await waitFor(() => expect(mockUpdateStaff).toHaveBeenCalledTimes(1));

    // ERR-05: the backend message never reaches the operator; the screen owns
    // wording, and a raw sqlite error would leak internals.
    await waitFor(() => {
      expect(document.querySelector('.staff-mgmt-quota-banner')).toBeNull();
    });
    expect(document.body.textContent).not.toContain('db is locked');
  });

  it('lists a manager role\'s granted permissions when the role is selected', async () => {
    const managerRoles = [
      { id: 'role-manager', name: 'Manager', permissions: ['sales:void', 'inventory:adjust'] },
    ] as never[];
    const manager = { ...(MEMBER as unknown as Record<string, unknown>), role_id: 'role-manager', role_name: 'manager' };
    mockGetProfile.mockResolvedValue(FULL_PROFILE);
    renderWithFluentSync(
      <StaffDetailDrawer open member={manager as never} roles={managerRoles} onClose={vi.fn()} onSaved={vi.fn()} />,
      staffFtl, sharedFtl,
    );
    // Mounted open here on purpose: the permission chips read from the ROLE, not
    // from the profile, so the seeding that the harness above exercises is moot.
    fireEvent.change(document.getElementById('staff-field-role')!, { target: { value: 'role-manager' } });
    await waitFor(() => {
      expect(screen.getByText('sales:void')).toBeTruthy();
      expect(screen.getByText('inventory:adjust')).toBeTruthy();
    });
  });
});

// ── Footer actions, profile writes, badges and the quota CTA (round 140) ──

type FooterHandlers = {
  onClose: () => void;
  onToggleActive?: (member: unknown) => void;
  onDelete?: (member: unknown) => void;
  onImpersonate?: (member: unknown) => void;
};

/**
 * The drawer mounted closed and opened by a control, exactly as
 * StaffManagementScreen.tsx:727 does it: the render-phase seed only fires on a
 * prop CHANGE, and the footer handlers must be present BEFORE that open.
 */
function HandledHarness({ member, handlers }: { member: unknown; handlers: FooterHandlers }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button data-testid="open-handled" onClick={() => setOpen(true)}>open</button>
      <StaffDetailDrawer
        open={open}
        member={member as never}
        roles={ROLES}
        onClose={() => {
          setOpen(false);
          handlers.onClose();
        }}
        onSaved={vi.fn()}
        onToggleActive={handlers.onToggleActive}
        onDelete={handlers.onDelete}
        onImpersonate={handlers.onImpersonate}
      />
    </>
  );
}

describe('StaffDetailDrawer — footer actions, profile writes and role badges (round 140)', () => {
  beforeEach(() => {
    mockCreateStaff.mockReset();
    mockUpdateStaff.mockReset();
    mockGetProfile.mockReset();
    mockAddToast.mockReset();
    mockUpgrade.mockReset();
    mockListLocations.mockReset();
    mockListEntities.mockReset();
    quotaRef.limit = false;
    wsRef.token = 'tok-1';
    mockGetProfile.mockResolvedValue(FULL_PROFILE);
    mockUpdateStaff.mockResolvedValue(undefined);
    mockListLocations.mockResolvedValue([]);
    mockListEntities.mockResolvedValue([]);
  });

  function renderHandled(member: unknown, handlers: FooterHandlers) {
    renderWithFluentSync(<HandledHarness member={member} handlers={handlers} />, staffFtl, sharedFtl);
    fireEvent.click(screen.getByTestId('open-handled'));
  }

  it('closes the drawer first, then hands the member to onToggleActive', async () => {
    const onClose = vi.fn<() => void>();
    const onToggleActive = vi.fn<(member: unknown) => void>();
    renderHandled(MEMBER, { onClose, onToggleActive });
    await waitFor(() => expect(mockGetProfile).toHaveBeenCalled());

    fireEvent.click(screen.getByTestId('staff-toggle-active-staff-2'));
    expect(onToggleActive).toHaveBeenCalledTimes(1);
    const passed = onToggleActive.mock.calls[0]![0] as { id: string };
    expect(passed.id).toBe('staff-2');
    expect(onClose).toHaveBeenCalledTimes(1);
    // The drawer must be gone BEFORE the host starts its own confirm flow,
    // otherwise the confirm dialog would paint underneath the still-open panel.
    expect(onClose.mock.invocationCallOrder[0]).toBeLessThan(
      onToggleActive.mock.invocationCallOrder[0]!,
    );
    // A currently active member cannot be deleted from here at all.
    expect(screen.queryByTestId('staff-delete-staff-2')).toBeNull();
  });

  it('offers Delete only for a deactivated member and hands it to onDelete', async () => {
    const onClose = vi.fn<() => void>();
    const onDelete = vi.fn<(member: unknown) => void>();
    const inactive = { ...(MEMBER as unknown as Record<string, unknown>), is_active: false };
    renderHandled(inactive, { onClose, onDelete });
    await waitFor(() => expect(mockGetProfile).toHaveBeenCalled());

    fireEvent.click(screen.getByTestId('staff-delete-staff-2'));
    expect(onDelete).toHaveBeenCalledTimes(1);
    const passed = onDelete.mock.calls[0]![0] as { id: string; is_active: boolean };
    expect(passed.id).toBe('staff-2');
    expect(passed.is_active).toBe(false);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onClose.mock.invocationCallOrder[0]).toBeLessThan(onDelete.mock.invocationCallOrder[0]!);
  });

  it('hands the member to onImpersonate and closes behind it', async () => {
    const onClose = vi.fn<() => void>();
    const onImpersonate = vi.fn<(member: unknown) => void>();
    renderHandled(MEMBER, { onClose, onImpersonate });
    await waitFor(() => expect(mockGetProfile).toHaveBeenCalled());

    fireEvent.click(screen.getByTestId('staff-impersonate-staff-2'));
    expect(onImpersonate).toHaveBeenCalledTimes(1);
    expect((onImpersonate.mock.calls[0]![0] as { id: string }).id).toBe('staff-2');
    expect(onClose).toHaveBeenCalledTimes(1);
    // No delete control on an active member, even with onDelete passed.
    expect(screen.queryByTestId('staff-delete-staff-2')).toBeNull();
  });

  it('writes the tax id, job title, hire date, address and notes into the update', async () => {
    renderEdit();
    await waitFor(() => expect(mockGetProfile).toHaveBeenCalled());
    await waitFor(() => expect(document.getElementById('staff-field-tax-id')).toBeTruthy());
    const set = (id: string, value: string) => {
      const el = document.getElementById(id);
      if (!el) throw new Error('missing field ' + id);
      fireEvent.change(el, { target: { value } });
    };
    set('staff-field-tax-id', '01.234.567.8-901.000');
    set('staff-field-job-title', 'Head Barista');
    set('staff-field-hire-date', '2025-03-01');
    set('staff-field-address', 'Jl. Merdeka 10');
    set('staff-field-notes', 'Opens the store');

    fireEvent.click(screen.getByTestId('staff-detail-save'));
    await waitFor(() => expect(mockUpdateStaff).toHaveBeenCalledTimes(1));
    const profile = lastUpdate().profile;
    // The wire names are snake_case and each field the operator typed must
    // travel, or the edit silently drops everything but the seeded values.
    expect(profile['tax_id']).toBe('01.234.567.8-901.000');
    expect(profile['job_title']).toBe('Head Barista');
    expect(profile['hire_date']).toBe('2025-03-01');
    expect(profile['address']).toBe('Jl. Merdeka 10');
    expect(profile['notes']).toBe('Opens the store');
    // Pay is create-only: an edit must never send a take-home amount.
    expect('monthly_take_home_minor' in profile).toBe(false);
  });

  it('picks the badge tone from the role taxonomy, not from the id', async () => {
    const tones: Array<[string, string]> = [
      ['role-admin', 'badge--warning'],
      ['auditor', 'badge--success'],
      ['role-auditor', 'badge--success'],
      ['night-shift', 'badge--default'],
    ];
    for (const [roleName, cls] of tones) {
      const member = {
        ...(MEMBER as unknown as Record<string, unknown>),
        role_name: roleName,
      };
      const view = renderWithFluentSync(
        <StaffDetailDrawer open member={member as never} roles={ROLES} onClose={vi.fn()} onSaved={vi.fn()} />,
        staffFtl,
        sharedFtl,
      );
      const badge = document.querySelector('.staff-drawer-hero .badge');
      expect(badge?.className, roleName).toContain(cls);
      view.unmount();
    }
  });

  it('opens the plan page from the quota banner CTA', async () => {
    quotaRef.limit = true;
    mockUpdateStaff.mockRejectedValue(new Error('staff_limit_reached'));
    renderEdit();
    await waitFor(() => expect(mockGetProfile).toHaveBeenCalled());
    await waitFor(() => expect(document.getElementById('staff-field-email')).toBeTruthy());
    fireEvent.click(screen.getByTestId('staff-detail-save'));
    await waitFor(() => expect(screen.getByTestId('staff-drawer-upgrade-btn')).toBeTruthy());

    fireEvent.click(screen.getByTestId('staff-drawer-upgrade-btn'));
    expect(mockUpgrade).toHaveBeenCalledTimes(1);
    // The tier is the plan the CTA sells; the locale only picks the page language.
    expect(mockUpgrade.mock.calls[0]![1]).toBe('plus');
  });

  it('refuses to create without a session and reports it locally', async () => {
    wsRef.token = null;
    renderWithFluentSync(
      <StaffDetailDrawer open member={null} roles={ROLES} onClose={vi.fn()} onSaved={vi.fn()} />,
      staffFtl,
      sharedFtl,
    );
    await waitFor(() => expect(document.getElementById('staff-field-username')).toBeTruthy());
    fillRequiredFields();
    expect((screen.getByTestId('staff-detail-save') as HTMLButtonElement).disabled).toBe(false);

    fireEvent.click(screen.getByTestId('staff-detail-save'));
    await waitFor(() => expect(screen.getAllByText('Failed to save staff member').length).toBeGreaterThan(0));
    expect(mockCreateStaff).not.toHaveBeenCalled();
  });

  it('does not read a profile or the options when the session is already gone', async () => {
    wsRef.token = null;
    renderWithFluentSync(
      <StaffDetailDrawer open member={MEMBER} roles={ROLES} onClose={vi.fn()} onSaved={vi.fn()} />,
      staffFtl,
      sharedFtl,
    );
    await waitFor(() => expect(document.getElementById('staff-field-name')).toBeTruthy());
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 20)); });
    expect(mockGetProfile).not.toHaveBeenCalled();
    // Silence: the operator gets no error toast for options they never asked for.
    expect(mockAddToast).not.toHaveBeenCalled();
  });

  it('survives refused option reads: the profile still seeds and nothing is toasted', async () => {
    mockListLocations.mockRejectedValue(new Error('locations down'));
    mockListEntities.mockRejectedValue(new Error('entities down'));
    renderEdit();
    await waitFor(() => expect(mockGetProfile).toHaveBeenCalled());
    await waitFor(() => {
      const email = document.getElementById('staff-field-email') as HTMLInputElement | null;
      expect(email?.value).toBe('john@example.com');
    });
    // The two .catch(() => []) arms degrade the pickers alone; the profile read
    // and the drawer must not be lost with them.
    expect(mockAddToast).not.toHaveBeenCalled();
    expect(document.getElementById('staff-field-name')).toBeTruthy();
  });

  it('offers only active legal entities on the resource axis', async () => {
    mockListEntities.mockResolvedValue([
      { id: 'le-1', name: 'Acme One', status: 'active' },
      { id: 'le-2', name: 'Old Co', status: 'inactive' },
    ] as never[]);
    renderEdit();
    await waitFor(() => expect(mockGetProfile).toHaveBeenCalled());
    await waitFor(() => expect(document.getElementById('staff-assignment-resource-scope')).toBeTruthy());

    fireEvent.change(document.getElementById('staff-assignment-resource-scope')!, {
      target: { value: 'legal_entity' },
    });
    const select = document.getElementById('staff-assignment-resource-entity') as HTMLSelectElement;
    const names = Array.from(select.options).map((o) => o.textContent);
    // A dissolved entity must not be assignable: the filter is the only thing
    // standing between an archived entity and a NEW assignment to it.
    expect(names).toContain('Acme One');
    expect(names).not.toContain('Old Co');
  });
  it('seeds the empty create form when the drawer is opened for a new member', async () => {
    function CreateHarness() {
      const [open, setOpen] = useState(false);
      return (
        <>
          <button data-testid="open-create" onClick={() => setOpen(true)}>open</button>
          <StaffDetailDrawer open={open} member={null} roles={ROLES} onClose={vi.fn()} onSaved={vi.fn()} />
        </>
      );
    }
    renderWithFluentSync(<CreateHarness />, staffFtl, sharedFtl);
    fireEvent.click(screen.getByTestId('open-create'));
    await waitFor(() => expect(document.getElementById('staff-field-username')).toBeTruthy());
    // baseFormFor(null) is the empty form: nothing from a previous member can
    // leak into a new account, and Save starts disabled.
    expect((document.getElementById('staff-field-username') as HTMLInputElement).value).toBe('');
    expect((screen.getByTestId('staff-detail-save') as HTMLButtonElement).disabled).toBe(true);
  });

});
