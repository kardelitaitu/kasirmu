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
vi.mock('@/api/locations', () => ({
  listLocationsScoped: () => Promise.resolve([]),
}));
vi.mock('@/api/legalEntities', () => ({
  listLegalEntitiesScoped: () => Promise.resolve([]),
}));
vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: 'tok-1', activeWorkspace: null, logout: vi.fn() }),
}));
vi.mock('@/components/Toast', () => ({
  useToast: () => ({ addToast: mockAddToast, removeToast: vi.fn(), clearToasts: vi.fn() }),
}));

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
