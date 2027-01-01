import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { screen, waitFor, within, fireEvent, act } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithProvidersSync } from '@/__tests__/test-utils/render';
import {
  assertAllInvokesHandled,
  recordUnmatchedInvoke,
  resetUnmatchedInvokes,
} from '@/__tests__/test-utils/invokeCoverage';
import staffFtl from '@/locales/staff.ftl?raw';
import StaffManagementScreen from '@/features/staff/StaffManagementScreen';
import { STAFF_TAB_IDS } from '@/features/staff/components/staffTabsModel';
import { useSubscription } from '@/contexts/SubscriptionContext';
import { ImpersonationProvider, useImpersonation } from '@/contexts/ImpersonationContext';
import { makeSubscriptionCaps } from '@/__tests__/test-utils/mocks/subscriptionCaps';

// The reduced-motion branch of handleBack cannot be reached by stubbing matchMedia: the
// real helper captures its MediaQueryList at MODULE LOAD (utils/animation.ts:9-11), long
// before a test runs. Hoisting a flag the helper can read for THIS case is the only shape
// that reaches `animDuration(150) === 0` without re-importing React itself.
const animBox = vi.hoisted(() => ({ zero: false }));
vi.mock('@/utils/animation', async (importOriginal) => {
  const actual = await importOriginal<Record<string, unknown>>();
  return {
    ...actual,
    prefersReducedMotion: () => animBox.zero,
    animDuration: (ms: number) => (animBox.zero ? 0 : ms),
  };
});

// FAST_WAIT: 5ms polling for async assertions (10x faster than default 50ms).
const FAST_WAIT = { interval: 5, timeout: 500 } as const;

const SAMPLE_ROLES = [
  { id: 'role-owner', name: 'owner', description: 'Owner', permissions: ['*'] },
  { id: 'role-admin', name: 'admin', description: 'Admin', permissions: ['staff:read', 'reports:view', 'analytics:view'] },
  { id: 'role-manager', name: 'manager', description: 'Manager', permissions: ['sales:view', 'reports:view', 'analytics:view', 'staff:read'] },
  { id: 'role-staff', name: 'staff', description: 'Staff', permissions: ['sales:process', 'sales:view'] },
  { id: 'role-auditor', name: 'auditor', description: 'Auditor', permissions: ['reports:view', 'audit:view'] },
  // A custom role must never appear in the five-role taxonomy dropdown.
  { id: 'role-custom', name: 'custom', description: 'Custom', permissions: [] },
];

/** Global fallback assignment (ADR #35 D5 + #47) carried by the staff DTO. */
const GLOBAL_ASSIGNMENT = {
  scope_mode: 'global',
  branches_all: true,
  branch_ids: [],
  workspaces_all: true,
  workspace_keys: [],
  scope_type: 'organization',
  scope_id: null,
};

const SAMPLE_STAFF = [
  { id: 'staff-1', username: 'jane', display_name: 'Jane Smith', phone: '+14155550111', role_id: 'role-owner', role_name: 'owner', is_active: true, national_id_masked: '*****6789', is_profile_complete: true, assignment: GLOBAL_ASSIGNMENT },
  { id: 'staff-2', username: 'john', display_name: 'John Doe', role_id: 'role-staff', role_name: 'staff', is_active: false, national_id_masked: '****', is_profile_complete: false, assignment: { scope_mode: 'scoped', branches_all: true, branch_ids: [], workspaces_all: false, workspace_keys: ['restaurant'], scope_type: 'organization', scope_id: null } },
];

/**
 * Trash fixtures. `deleted_at` is exactly 40 days old, so the window's own
 * arithmetic (90 - 40) is what the row must print — a hardcoded "50 days"
 * in the component would pass this too, which is why the assertion reads the
 * rendered day count rather than a fixed string in the source.
 */
const TRASHED_STAFF = [
  { ...SAMPLE_STAFF[1], deleted_at: new Date(Date.now() - 40 * 86_400_000).toISOString() },
];
const TRASHED_ROLES = [
  { id: 'role-night-manager', name: 'Night Manager', description: 'Overnight shift lead', permissions: [], is_builtin: false, reference_count: 0, holder_count: 0, grant_count: 0, deleted_at: new Date(Date.now() - 40 * 86_400_000).toISOString() },
];

/** Store profiles = the branch ids the assignment scopes on. */
const SAMPLE_BRANCHES = [
  { id: 'store-a', name: 'Jakarta HQ', address: '', tax_id: '', currency: 'IDR', timezone: 'Asia/Jakarta', is_primary: true, created_at: '', updated_at: '' },
  { id: 'store-b', name: 'Bandung Branch', address: '', tax_id: '', currency: 'IDR', timezone: 'Asia/Jakarta', is_primary: false, created_at: '', updated_at: '' },
];

/** A complete ADR #35 D6 profile as `get_staff_profile_scoped` returns it. */
const SAMPLE_PROFILE = {
  user_id: 'staff-2',
  username: 'john',
  display_name: 'John Doe',
  date_of_birth: '1990-05-14',
  phone: '+14155550123',
  national_id_type: 'ssn',
  national_id: '123456789',
  national_id_masked: '*****6789',
  email: 'john@example.com',
  monthly_take_home_minor: 5_000_000,
  emergency_contact_name: 'Jane',
  emergency_contact_phone: '+14155550987',
  job_title: '',
  notes: '',
  is_complete: true,
};

const {
  invokeMock,
  setActiveWorkspaceMock,
  sessionPermissions,
  mockActiveInstance,
  workspaceSession,
} = vi.hoisted(() => ({
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  invokeMock: vi.fn() as any,
  /** The back control's destination setter, from the mocked WorkspaceContext. */
  setActiveWorkspaceMock: vi.fn(),
  /**
   * The granted keys the mocked session carries. Mutable because the screen has
   * three separately-gated surfaces and a suite has to be able to hold ONE of
   * them back: the Trash tab and the card's Delete action both hang off
   * `staff:delete`, which the base session below deliberately does not carry.
   */
  sessionPermissions: ['operator:impersonate', 'staff:manage_roles'] as string[],
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  mockActiveInstance: { store_name: 'Main Store', name: 'Admin' } as any,
  /**
   * The session token the mocked WorkspaceContext hands out, and the provider's
   * explanation for a failed mint. Mutable so one case can render the state a real
   * install reached on 2026-12-14: boot resolved to a location with no workspaces,
   * create_session never ran, and the token was null for the whole app session.
   */
  workspaceSession: { token: 'session-1' as string | null, error: null as string | null },
}));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: invokeMock,
}));

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({
    // Granted keys, for the two controls this surface gates: the row's
    // Impersonate action (`operator:impersonate`) and the Roles tab
    // (`staff:manage_roles`). Both keys are needed, and that is `passesGate`'s
    // rule rather than a convenience: once a session carries ANY granted key,
    // `requiredPermission` is authoritative and the role fallback no longer
    // applies — so listing one key and not the other hides the Roles tab.
    session: {
      user_id: 'test',
      display_name: 'Test',
      role_name: 'owner',
      role_id: 'role-1',
      permissions: [...sessionPermissions],
    },
    loading: false,
    error: null,
    login: vi.fn(),
    logout: vi.fn(),
    clearError: vi.fn(),
    isManager: true,
    isOwner: true,
  }),
}));

vi.mock('@/contexts/WorkspaceContext', () => ({
  // `setActiveWorkspace` is what the back control calls through useWorkspaceNav;
  // without it a click on the only route off this page throws instead of
  // navigating.
  useWorkspace: () => ({
    sessionToken: workspaceSession.token,
    sessionError: workspaceSession.error,
    setActiveWorkspace: setActiveWorkspaceMock,
    activeInstance: mockActiveInstance,
  }),
}));

beforeEach(() => {
  invokeMock.mockClear();
  setActiveWorkspaceMock.mockClear();
  resetUnmatchedInvokes();
  sessionPermissions.length = 0;
  sessionPermissions.push('operator:impersonate', 'staff:manage_roles');
  workspaceSession.token = 'session-1';
  workspaceSession.error = null;
  // The tab is reflected in the route hash, so a case that switched tabs
  // would otherwise leave the next render mounting on the Roles tab.
  window.location.hash = '';
  invokeMock.mockImplementation(defaultInvokeTable);
});

afterEach(() => assertAllInvokesHandled('StaffManagementScreen'));

/**
 * The default command table, hoisted out of `beforeEach` so a case that needs
 * to change ONE answer can spread this and override that key instead of
 * re-listing every command it does not care about. A test that copies the
 * whole chain loses any command the copy forgot, and the failure then points
 * at the wrong thing.
 */
function defaultInvokeTable(cmd: string): Promise<unknown> {
  const staff = staffInvokeTable(cmd);
  if (staff !== undefined) return staff;
  const workspace = workspaceInvokeTable(cmd);
  if (workspace !== undefined) return workspace;
  recordUnmatchedInvoke(cmd);
  return Promise.reject(new Error(`Unknown command: ${cmd}`));
}

/** Staff/role/profile commands of the default table; undefined when `cmd`
 *  is not one of them. */
function staffInvokeTable(cmd: string): Promise<unknown> | undefined {
  if (cmd === 'list_staff_scoped') return Promise.resolve(SAMPLE_STAFF);
  if (cmd === 'list_roles_scoped') return Promise.resolve(SAMPLE_ROLES);
  if (cmd === 'list_permission_keys_scoped') return Promise.resolve([]);
  if (cmd === 'create_staff_scoped') return Promise.resolve({ ...SAMPLE_STAFF[0], username: 'newuser' });
  if (cmd === 'update_staff_scoped') return Promise.resolve(SAMPLE_STAFF[0]);
  if (cmd === 'get_staff_profile_scoped') return Promise.resolve(SAMPLE_PROFILE);
  if (cmd === 'impersonate_user_scoped') {
    return Promise.resolve({ session_token: 'imp-token', user_id: 'staff-1', display_name: 'Jane Smith', expires_at: '' });
  }
  return undefined;
}

/** Workspace/location/trash/legal/brand commands of the default table;
 *  undefined when `cmd` is not one of them. */
function workspaceInvokeTable(cmd: string): Promise<unknown> | undefined {
  if (cmd === 'list_all_workspaces_scoped') return Promise.resolve([
    { key: 'restaurant' , name: 'Restaurant', description: 'Dine-in service', icon: 'restaurant' },
    { key: 'store', name: 'Retail Store', description: 'Retail counter', icon: 'store' },
  ]);
  if (cmd === 'list_locations_scoped') return Promise.resolve(SAMPLE_BRANCHES);
  if (cmd === 'list_staff_trash_scoped') return Promise.resolve(TRASHED_STAFF);
  if (cmd === 'list_role_trash_scoped') return Promise.resolve(TRASHED_ROLES);
  if (cmd === 'restore_staff_scoped') return Promise.resolve({ ...SAMPLE_STAFF[1] });
  if (cmd === 'restore_role_scoped') return Promise.resolve({ ...TRASHED_ROLES[0] });
  if (cmd === 'delete_staff_scoped') return Promise.resolve(null);
  if (cmd === 'list_legal_entities_scoped') {
    return Promise.resolve([
      {
        id: 'default:default-legal-entity',
        tenantId: 'default',
        name: 'Default Legal Entity',
        legalName: 'Default Legal Entity',
        registrationNumber: '',
        taxId: '',
        status: 'active',
        createdAt: '',
        updatedAt: '',
      },
    ]);
  }
  // Reached via the app shell's branding provider, not the screen itself.
  // Without it every test below rendered the error branch -- 23 of 26.
  // Shape matches the other suites that mock this (CloudSyncSettings.test.tsx).
  if (cmd === 'get_brand_settings' || cmd === 'get_brand_settings_scoped') {
    return Promise.resolve({ primary_colour: '#4f46e5', logo_path: null, store_name: '' });
  }
  return undefined;
}

async function waitForTable() {
  await screen.findByRole('list', { name: /staff members/i });
}

/** Fill the 8 required profile fields in the add/edit dialog. */
async function fillRequiredProfile(dialog: HTMLElement) {
  fireEvent.change(within(dialog).getByLabelText('Date of Birth *'), { target: { value: '1990-05-14' } });
  fireEvent.change(within(dialog).getByLabelText('Phone *'), { target: { value: '+14155550123' } });
  fireEvent.change(within(dialog).getByLabelText('National ID Type *'), { target: { value: 'ssn' } });
  fireEvent.change(within(dialog).getByLabelText('National ID *'), { target: { value: '123456789' } });
  fireEvent.change(within(dialog).getByLabelText('Email *'), { target: { value: 'new@example.com' } });
  fireEvent.change(within(dialog).getByLabelText('Monthly Take-Home Pay *'), { target: { value: '5000000' } });
  fireEvent.change(within(dialog).getByLabelText('Emergency Contact *'), { target: { value: 'Bob' } });
  fireEvent.change(within(dialog).getByLabelText('Emergency Contact Phone *'), { target: { value: '+14155550987' } });
}

describe('StaffManagementScreen', () => {
  it('renders the Staff and Roles tabs with the add button', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    expect(screen.getByRole('tab', { name: 'Staff' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('tab', { name: 'Roles' })).toHaveAttribute('aria-selected', 'false');
    expect(screen.getByRole('button', { name: /add staff/i })).toBeInTheDocument();
    expect(screen.getByTestId('staff-mgmt-header')).toBeInTheDocument();
    expect(screen.getByTestId('staff-management-icon')).toBeInTheDocument();
    expect(screen.getByTestId('staff-management-title')).toHaveTextContent('Staff Management');
  });

  it('explains a missing session token instead of rendering an empty successful list', async () => {
    // MEASURED 2026-12-14 on a real install: boot resolved to the shell's placeholder
    // location, which owned no workspace_instances, so `create_session` was never
    // called and the token stayed null for the life of the app. `load()` returned on
    // that null and the screen painted an empty staff list as if the merchant had no
    // staff — no alert, nothing in the log. Dump-and-retry looked identical to a
    // working screen. The token is deliberately withheld here so the message is the
    // only thing that can explain the emptiness.
    workspaceSession.token = null;
    workspaceSession.error = null;
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(
      'Could not start the session for this workspace. Check the details and try again.'
    );
    expect(
      invokeMock.mock.calls.filter((call: unknown[]) => call[0] === 'list_staff_scoped')
    ).toHaveLength(0);
  });

  it('calls goToWorkspacePicker and clears hash when back button is clicked', async () => {
    window.location.hash = '#/staff';
    const { container } = renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    const backBtn = screen.getByTestId('staff-back-btn');
    fireEvent.click(backBtn);
    expect(container.querySelector('.staff-mgmt')).toHaveClass('staff-mgmt--exiting');
    await waitFor(() => {
      expect(window.location.hash).toBe('');
    });
  });

  it('swaps the header action to Add New Role on the Roles tab, and opens it as a popup', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    fireEvent.click(screen.getByRole('tab', { name: 'Roles' }));

    // One action slot: the create affordance belongs to the tab on screen.
    expect(screen.getByRole('tab', { name: 'Roles' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.queryByRole('button', { name: /add staff/i })).not.toBeInTheDocument();
    // Located by testid, and still named for a screen reader.
    const addRole = screen.getByTestId('staff-add-role-btn');
    expect(addRole).toHaveAccessibleName('Add New Role');
    // The panel mounts on first visit; the handle the button reaches through
    // only exists once it has.
    await waitFor(() => expect(document.querySelector('.role-authoring')).not.toBeNull());

    fireEvent.click(addRole);
    expect(screen.getByRole('dialog')).toHaveTextContent('Add New Role');
  });

  it('dismisses the role editor when the route leaves the Roles tab', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    fireEvent.click(screen.getByRole('tab', { name: 'Roles' }));
    await waitFor(() => expect(document.querySelector('.role-authoring')).not.toBeNull());
    fireEvent.click(screen.getByTestId('staff-add-role-btn'));
    expect(screen.getByRole('dialog')).toBeInTheDocument();

    // Reached the way it really happens: the popup is a portal, so its overlay
    // covers the tab strip and no CLICK can switch tabs underneath it. A
    // hashchange can — a deep link, or the browser's Back button — and without
    // the panel dismissing its own modals the dialog would outlive the view it
    // edits, still mounted in document.body and still in the a11y tree.
    act(() => {
      window.location.hash = '#/staff';
      window.dispatchEvent(new HashChangeEvent('hashchange'));
    });

    expect(screen.getByRole('tab', { name: 'Staff' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    // The action follows the tab back, so the dismissed editor leaves no
    // create affordance behind.
    expect(screen.getByRole('button', { name: /add staff/i })).toBeInTheDocument();
  });

  it('renders a card per staff member', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    expect(screen.getAllByText('Jane Smith').length).toBeGreaterThan(0);
    expect(screen.getAllByText('John Doe').length).toBeGreaterThan(0);
    expect(screen.getByText('jane')).toBeInTheDocument();
    expect(screen.getByText('john')).toBeInTheDocument();
    expect(screen.getAllByText('owner').length).toBeGreaterThan(0);
    expect(screen.getAllByText('staff').length).toBeGreaterThan(0);
    // Active/Inactive appear three times each now — the stat tile, the filter
    // chip and the card's status pill — so this asserts presence, not uniqueness.
    expect(screen.getAllByText('Active').length).toBeGreaterThan(0);
    expect(screen.getAllByText('Inactive').length).toBeGreaterThan(0);
  });

  it('shows empty state when no staff', async () => {
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_staff_scoped') return Promise.resolve([]);
      if (cmd === 'list_roles_scoped') return Promise.resolve(SAMPLE_ROLES);
      if (cmd === 'list_all_workspaces_scoped') return Promise.resolve([]);
      return Promise.resolve([]);
    });
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitFor(() => {
      expect(screen.getByText(/no staff members yet/i)).toBeInTheDocument();
    }, FAST_WAIT);
    // The empty state's CTA is the shared Button `EmptyState` renders, tagged by
    // this screen — so it is locatable without matching the English label.
    const emptyCta = screen.getByTestId('staff-empty-cta');
    expect(emptyCta).toHaveTextContent(/add your first staff member/i);
    expect(emptyCta.className).toMatch(/\bbtn(--|$)/);
    fireEvent.click(emptyCta);
    expect(await screen.findByRole('dialog')).toBeInTheDocument();
  });

  it('shows loading skeleton initially', async () => {
    invokeMock.mockImplementation(() => new Promise(() => {}));
    const { container } = renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    const skeleton = container.querySelector('[aria-hidden="true"].staff-mgmt-loading-skeleton');
    expect(skeleton).toBeInTheDocument();
    expect(screen.queryByText(/loading staff/i)).not.toBeInTheDocument();
  });

  it('opens add modal', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    fireEvent.click(screen.getByRole('button', { name: /add staff/i }));
    const dialog = screen.getByRole('dialog');
    expect(dialog).toBeInTheDocument();
    expect(dialog).toHaveTextContent(/add staff member/i);
  });

  it('opens edit modal pre-filled', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    const editBtn = screen.getByRole('button', { name: /edit.*jane smith/i });
    fireEvent.click(editBtn);
    const dialog = screen.getByRole('dialog');
    expect(dialog).toBeInTheDocument();
    expect(dialog).toHaveTextContent(/edit staff member/i);
  });

  // ── STAFF-09 regression — editing must not reactivate inactive staff ─

  it('preserves is_active when editing an inactive member', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    // Edit John (inactive) and save a profile change.
    const editBtn = screen.getByRole('button', { name: /edit.*john doe/i });
    fireEvent.click(editBtn);
    const dialog = await screen.findByRole('dialog');
    // ADR #35 D6: the edit form is pre-filled from get_staff_profile_scoped.
    await waitFor(() => {
      expect(within(dialog).getByLabelText('Date of Birth *')).toHaveValue('1990-05-14');
    }, FAST_WAIT);
    fireEvent.change(within(dialog).getByRole('textbox', { name: /display name/i }), { target: { value: 'John D.' } });
    fireEvent.click(within(dialog).getByRole('button', { name: /update/i }));

    // update_staff_scoped must carry is_active: false (unchanged), not true.
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('update_staff_scoped', expect.objectContaining({
        sessionToken: 'session-1',
        args: expect.objectContaining({
          id: 'staff-2',
          is_active: false,
        }),
      }));
    }, FAST_WAIT);
  });

  // ── New edge-case tests ─────────────────────────────────────────

  it('deactivates an active staff member after confirming the dialog (STAFF-10)', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    // Click card to open edit drawer
    fireEvent.click(screen.getByTestId('staff-edit-staff-1'));

    // The drawer action, located by testid; the accessible name still carries the
    // member, which is what a screen reader announces.
    const deactivateBtn = await screen.findByTestId('staff-toggle-active-staff-1');
    expect(deactivateBtn).toHaveAccessibleName(/deactivate.*jane smith/i);
    fireEvent.click(deactivateBtn);

    // The confirmation dialog must appear before any request is sent.
    const dialog = await screen.findByRole('dialog');
    expect(dialog).toBeInTheDocument();
    expect(invokeMock).not.toHaveBeenCalledWith('update_staff_scoped', expect.objectContaining({
      args: expect.objectContaining({ id: 'staff-1', is_active: false }),
    }));

    // Confirm the deactivation through the shared dialog's own control.
    fireEvent.click(within(dialog).getByTestId('confirm-dialog-confirm'));

    // update_staff_scoped should be called with is_active: false
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('update_staff_scoped', expect.objectContaining({
        sessionToken: 'session-1',
        args: expect.objectContaining({
          id: 'staff-1',
          is_active: false,
        }),
      }));
    }, FAST_WAIT);
  });

  it('reactivates an inactive staff member when Restore is clicked', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    // Click card to open edit drawer
    fireEvent.click(screen.getByTestId('staff-edit-staff-2'));

    // The Restore control is the same toggle in its other state, located in drawer footer
    const restoreBtn = await screen.findByTestId('staff-toggle-active-staff-2');
    fireEvent.click(restoreBtn);

    // update_staff_scoped wraps args in { args } — assert the inner payload
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('update_staff_scoped', expect.objectContaining({
        sessionToken: 'session-1',
        args: expect.objectContaining({
          id: 'staff-2',
          is_active: true,
        }),
      }));
    }, FAST_WAIT);
  });

  it('restores an inactive member ONCE when Restore is double-tapped', async () => {
    // The reactivate path has no confirmation dialog: nothing but the guard stands between
    // a double tap and two `update_staff_scoped` calls, each computing
    // `is_active: !member.is_active` from the same stale row.
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    fireEvent.click(screen.getByTestId('staff-edit-staff-2'));

    const restoreBtn = await screen.findByTestId('staff-toggle-active-staff-2');
    act(() => {
      fireEvent.click(restoreBtn);
      fireEvent.click(restoreBtn);
    });

    await waitFor(() => {
      const calls = invokeMock.mock.calls.filter(
        (c: unknown[]) => c[0] === 'update_staff_scoped'
          && (c[1] as { args?: { id?: string } })?.args?.id === 'staff-2',
      );
      expect(calls, 'a double tap restored the member twice').toHaveLength(1);
    }, FAST_WAIT);
  });

  it('closes the add modal when Escape is pressed', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    // Open add modal
    fireEvent.click(screen.getByRole('button', { name: /add staff/i }));
    expect(screen.getByRole('dialog')).toBeInTheDocument();

    // Press Escape — kept as userEvent.keyboard because the modal's
    // useFocusTrap hook uses a native addEventListener for keydown,
    // which userEvent simulates more faithfully than fireEvent.keyDown.
    const user = userEvent.setup();
    await user.keyboard('{Escape}');

    await waitFor(() => {
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    }, FAST_WAIT);
  });

  it('creates a new staff member via the add modal', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    // Open add modal and fill form
    fireEvent.click(screen.getByRole('button', { name: /add staff/i }));
    const dialog = screen.getByRole('dialog');

    // Fill username — fireEvent.change saves ~140ms vs userEvent.type
    fireEvent.change(within(dialog).getByRole('textbox', { name: /username/i }), { target: { value: 'newuser' } });

    // Fill display name
    fireEvent.change(within(dialog).getByRole('textbox', { name: /display name/i }), { target: { value: 'New User' } });

    // Fill PIN — use placeholder to avoid matching both label and input elements
    fireEvent.change(within(dialog).getByPlaceholderText(/enter pin/i), { target: { value: '1234' } });

    // Select a role
    fireEvent.change(within(dialog).getByRole('combobox', { name: /^role/i }), { target: { value: 'role-staff' } });

    // ADR #35 D6: creation requires the 9 mandatory fields.
    await fillRequiredProfile(dialog);

    // Click Create
    fireEvent.click(within(dialog).getByRole('button', { name: /create/i }));

    // create_staff_scoped wraps args in { args }
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('create_staff_scoped', expect.objectContaining({
        sessionToken: 'session-1',
        args: expect.objectContaining({
          username: 'newuser',
        }),
      }));
    }, FAST_WAIT);

    // Modal should close
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    }, FAST_WAIT);
  });

  // ── ADR #35 D6 UI behaviors ────────────────────────────────────

  it('shows username, phone and workspace, and no identity document', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    const janeCard = screen.getByTestId('staff-card-staff-1');
    expect(within(janeCard).getByText('jane')).toBeInTheDocument();
    expect(within(janeCard).getByText('+14155550111')).toBeInTheDocument();
    expect(within(janeCard).getByText('All')).toBeInTheDocument();
    // The card prints no national id at all now — not even the last-4 mask the
    // table used to carry (ADR #35 D6 keeps the full value out of the list
    // payload; the mask belongs in the edit drawer). Pinned so identity data
    // cannot creep back onto the roster unnoticed.
    expect(screen.queryByText('*****6789')).not.toBeInTheDocument();
    expect(screen.queryByText('123456789')).not.toBeInTheDocument();
  });

  it('does not clutter the staff card with a profile incomplete badge', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    // The card keeps identity clean without rendering the incomplete badge.
    expect(screen.queryByText(/profile incomplete/i)).not.toBeInTheDocument();
  });

  it('disables role and workspace assignment while the profile is incomplete', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    fireEvent.click(screen.getByRole('button', { name: /edit.*john doe/i }));
    const dialog = await screen.findByRole('dialog');
    await waitFor(() => {
      expect(within(dialog).getByLabelText('Date of Birth *')).toHaveValue('1990-05-14');
    }, FAST_WAIT);
    // Role selector and assignment section are disabled for incomplete
    // profiles (a disabled fieldset drops its children from the a11y tree,
    // so assert on the fieldset itself).
    expect(within(dialog).getByRole('combobox', { name: /^role/i })).toBeDisabled();
    expect(within(dialog).getByRole('group', { name: /assignment access/i })).toBeDisabled();
  });

  it('blocks create submission with per-field errors when a required profile field is missing', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    fireEvent.click(screen.getByRole('button', { name: /add staff/i }));
    const dialog = screen.getByRole('dialog');
    fireEvent.change(within(dialog).getByRole('textbox', { name: /username/i }), { target: { value: 'newuser' } });
    fireEvent.change(within(dialog).getByRole('textbox', { name: /display name/i }), { target: { value: 'New User' } });
    fireEvent.change(within(dialog).getByPlaceholderText(/enter pin/i), { target: { value: '1234' } });
    fireEvent.change(within(dialog).getByRole('combobox', { name: /^role/i }), { target: { value: 'role-staff' } });
    fireEvent.click(within(dialog).getByRole('button', { name: /create/i }));

    // The submit must be blocked and per-field errors shown (localized).
    await waitFor(() => {
      expect(within(dialog).getAllByText(/date of birth is required/i).length).toBeGreaterThan(0);
    }, FAST_WAIT);
    expect(within(dialog).getAllByText(/email address is required/i).length).toBeGreaterThan(0);
    expect(invokeMock).not.toHaveBeenCalledWith('create_staff_scoped', expect.anything());
    // The dialog stays open.
    expect(within(dialog).getByRole('button', { name: /create/i })).toBeInTheDocument();
  });

  it('handles save failure gracefully in add modal', async () => {
    // Mock create_staff_scoped to fail
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'create_staff_scoped') return Promise.reject(new Error('DB error'));
      if (cmd === 'list_staff_scoped') return Promise.resolve(SAMPLE_STAFF);
      if (cmd === 'list_roles_scoped') return Promise.resolve(SAMPLE_ROLES);
      if (cmd === 'list_all_workspaces_scoped') return Promise.resolve([]);
      return Promise.resolve([]);
    });

    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    // Open add modal and fill form
    fireEvent.click(screen.getByRole('button', { name: /add staff/i }));
    const dialog = screen.getByRole('dialog');

    fireEvent.change(within(dialog).getByRole('textbox', { name: /username/i }), { target: { value: 'newuser' } });
    fireEvent.change(within(dialog).getByRole('textbox', { name: /display name/i }), { target: { value: 'New User' } });
    fireEvent.change(within(dialog).getByPlaceholderText(/enter pin/i), { target: { value: '1234' } });
    fireEvent.change(within(dialog).getByRole('combobox', { name: /role/i }), { target: { value: 'role-staff' } });

    fireEvent.click(within(dialog).getByRole('button', { name: /create/i }));

    // Modal should stay open after failure
    await waitFor(() => {
      expect(screen.getByRole('dialog')).toBeInTheDocument();
    }, FAST_WAIT);
  });

  it('shows the quota banner and CTA when a REACTIVATION is refused by the tier cap', async () => {
    // The cap is enforced on the inactive -> active transition as well as on
    // create (core `update_user_in_tx` vetoes the post-update count), so this
    // rejection is reachable from the roster's own power button. Before the
    // fix the catch showed the generic save-failed toast, which told the
    // operator nothing about why an account they can see refuses to switch on.
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'update_staff_scoped') {
        return Promise.reject(
          new Error(
            "Error invoking remote method 'update_staff_scoped': Error: " +
              JSON.stringify({
                kind: 'core',
                subKind: 'subscriptionLimitExceeded',
                message:
                  'Your Free tier allows maximum 1 staff users. You currently have 1. Upgrade to add more.',
              }),
          ),
        );
      }
      if (cmd === 'list_staff_scoped') return Promise.resolve(SAMPLE_STAFF);
      if (cmd === 'list_roles_scoped') return Promise.resolve(SAMPLE_ROLES);
      if (cmd === 'list_all_workspaces_scoped') return Promise.resolve([]);
      return Promise.resolve([]);
    });

    renderWithProvidersSync(
      <ImpersonationProvider>
        <StaffManagementScreen />
      </ImpersonationProvider>,
      staffFtl,
    );
    await waitForTable();

    // staff-2 is the inactive member, so this click is the reactivation half.
    fireEvent.click(screen.getByTestId('staff-edit-staff-2'));
    fireEvent.click(await screen.findByTestId('staff-toggle-active-staff-2'));

    // The same message and the same escape route the drawer shows for a refused
    // CREATE, because it is the same fact. The two branches are if/else, so
    // this banner appearing is itself the proof the generic path was not taken.
    await waitFor(() => {
      expect(screen.getByText(/your plan allows a limited number of staff/i)).toBeInTheDocument();
    }, FAST_WAIT);
    expect(screen.getByTestId('staff-quota-blocked-upgrade-btn')).toHaveTextContent(/upgrade plan/i);
  });

  it('shows the upgrade CTA when staff creation hits the tier staff limit (C1.1)', async () => {
    // The backend rejects past the tier cap with subKind subscriptionLimitExceeded.
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'create_staff_scoped') {
        return Promise.reject(
          new Error(
            "Error invoking remote method 'create_staff_scoped': Error: " +
              JSON.stringify({
                kind: 'core',
                subKind: 'subscriptionLimitExceeded',
                message: 'Your Free tier allows maximum 1 staff users. You currently have 1. Upgrade to add more.',
              }),
          ),
        );
      }
      if (cmd === 'list_staff_scoped') return Promise.resolve(SAMPLE_STAFF);
      if (cmd === 'list_roles_scoped') return Promise.resolve(SAMPLE_ROLES);
      if (cmd === 'list_all_workspaces_scoped') return Promise.resolve([]);
      return Promise.resolve([]);
    });

    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    fireEvent.click(screen.getByRole('button', { name: /add staff/i }));
    const dialog = screen.getByRole('dialog');

    fireEvent.change(within(dialog).getByRole('textbox', { name: /username/i }), { target: { value: 'newuser' } });
    fireEvent.change(within(dialog).getByRole('textbox', { name: /display name/i }), { target: { value: 'New User' } });
    fireEvent.change(within(dialog).getByPlaceholderText(/enter pin/i), { target: { value: '1234' } });
    fireEvent.change(within(dialog).getByRole('combobox', { name: /role/i }), { target: { value: 'role-staff' } });
    await fillRequiredProfile(dialog);

    fireEvent.click(within(dialog).getByRole('button', { name: /create/i }));

    // The quota banner replaces the generic error: message + upgrade CTA.
    await waitFor(() => {
      expect(screen.getByText(/your plan allows a limited number of staff/i)).toBeInTheDocument();
    }, FAST_WAIT);
    expect(within(dialog).getByTestId('staff-drawer-upgrade-btn')).toHaveTextContent(/upgrade plan/i);
  });

  it('renders the workspace column from the DTO assignment (spec 0048)', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    // Scoped to each member's card: "All" is also the roster's status-filter
    // chip, so a page-level getByText would match more than one node.
    expect(within(screen.getByTestId('staff-card-staff-1')).getByText('All')).toBeInTheDocument();
    expect(within(screen.getByTestId('staff-card-staff-2')).getByText('Restaurant')).toBeInTheDocument();
  });

  // ── Five-role taxonomy (ADR #35 D4 / spec 0048) ───────────────────

  it('presents exactly the five-role taxonomy in the role dropdown', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    fireEvent.click(screen.getByRole('button', { name: /add staff/i }));
    const dialog = screen.getByRole('dialog');
    const combobox = within(dialog).getByRole('combobox', { name: /^role/i });
    const options = within(combobox).getAllByRole('option').map((o) => o.textContent);
    // First option is the placeholder; then Owner → Admin → Manager →
    // Staff → Auditor — the custom role is absent.
    expect(options[0]).toMatch(/select a role/i);
    expect(options.slice(1)).toEqual([
      expect.stringMatching(/owner/i),
      expect.stringMatching(/admin/i),
      expect.stringMatching(/manager/i),
      expect.stringMatching(/staff/i),
      expect.stringMatching(/auditor/i),
    ]);
    expect(options.join(' | ')).not.toMatch(/custom/i);
  });

  it('shows the selected role\'s granted permission keys as chips', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    fireEvent.click(screen.getByRole('button', { name: /add staff/i }));
    const dialog = screen.getByRole('dialog');
    const combobox = within(dialog).getByRole('combobox', { name: /^role/i });

    // No role selected yet — no chip row.
    expect(screen.queryByText('Role permissions')).not.toBeInTheDocument();

    fireEvent.change(combobox, { target: { value: 'role-manager' } });
    // The chip row renders the role's granted keys (0046) verbatim.
    expect(screen.getByText('Role permissions')).toBeInTheDocument();
    expect(screen.getByText('analytics:view')).toBeInTheDocument();
    expect(screen.getByText('staff:read')).toBeInTheDocument();

    // Switching roles swaps the chips.
    fireEvent.change(combobox, { target: { value: 'role-staff' } });
    expect(screen.queryByText('analytics:view')).not.toBeInTheDocument();
    expect(screen.getByText('sales:process')).toBeInTheDocument();
  });

  // ── Assignment editor (ADR #35 D5 / spec 0048) ───────────────────

  it('pre-fills the assignment editor from the member DTO', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    // John is scoped → the scoped radio is selected and his workspace list
    // shows the checked restaurant.
    fireEvent.click(screen.getByRole('button', { name: /edit.*john doe/i }));
    const dialog = await screen.findByRole('dialog');
    await waitFor(() => {
      expect(within(dialog).getByLabelText('Date of Birth *')).toHaveValue('1990-05-14');
    }, FAST_WAIT);
    expect(within(dialog).getByLabelText('Restrict by branch or workspace')).toBeChecked();
    expect(within(dialog).getByLabelText('All branches')).toBeChecked();
    expect(within(dialog).getByLabelText('All workspaces')).not.toBeChecked();
    expect(within(dialog).getByLabelText(/Restaurant/)).toBeChecked();
  });

  it('saves a scoped assignment with branch and workspace lists', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    // Jane is global — switch her to scoped with a branch + workspace list.
    fireEvent.click(screen.getByRole('button', { name: /edit.*jane smith/i }));
    const dialog = await screen.findByRole('dialog');
    await waitFor(() => {
      expect(within(dialog).getByLabelText('Date of Birth *')).toHaveValue('1990-05-14');
    }, FAST_WAIT);
    fireEvent.click(within(dialog).getByLabelText('Restrict by branch or workspace'));
    fireEvent.click(within(dialog).getByLabelText('All branches'));
    fireEvent.click(within(dialog).getByLabelText(/Bandung Branch/));
    fireEvent.click(within(dialog).getByLabelText('All workspaces'));
    fireEvent.click(within(dialog).getByLabelText(/Retail Store/));

    fireEvent.click(within(dialog).getByRole('button', { name: /update/i }));

    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('update_staff_scoped', expect.objectContaining({
        sessionToken: 'session-1',
        args: expect.objectContaining({
          id: 'staff-1',
          assignment: {
            scope_mode: 'scoped',
            branches_all: false,
            branch_ids: ['store-b'],
            workspaces_all: false,
            workspace_keys: ['store'],
            // The org-wide axis default rides along (ADR #47).
            scope_type: 'organization',
          },
        }),
      }));
    }, FAST_WAIT);
  });

  it('blocks saving a scoped assignment with an empty list dimension', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    // John is scoped with workspace list [restaurant] — uncheck restaurant,
    // leaving the list empty, which per ADR #35 D5 is a deny, never an
    // implicit "all" — saving must block.
    fireEvent.click(screen.getByRole('button', { name: /edit.*john doe/i }));
    const dialog = await screen.findByRole('dialog');
    await waitFor(() => {
      expect(within(dialog).getByLabelText('Date of Birth *')).toHaveValue('1990-05-14');
    }, FAST_WAIT);
    fireEvent.click(within(dialog).getByLabelText(/Restaurant/));

    expect(within(dialog).getByRole('button', { name: /update/i })).toBeDisabled();
  });

  it('binds a manager to one location via the ADR #47 resource scope', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    // Jane is org-wide — scope her to the Bandung location. The wire must
    // carry scope_type=location + scope_id=store-b, and the save button
    // must stay disabled until a resource is chosen.
    fireEvent.click(screen.getByRole('button', { name: /edit.*jane smith/i }));
    const dialog = await screen.findByRole('dialog');
    await waitFor(() => {
      expect(within(dialog).getByLabelText('Date of Birth *')).toHaveValue('1990-05-14');
    }, FAST_WAIT);

    const scopeSelect = within(dialog).getByLabelText(/resource scope/i);
    fireEvent.change(scopeSelect, { target: { value: 'location' } });

    // No location chosen yet — the pair is invalid, save is blocked.
    expect(within(dialog).getByRole('button', { name: /update/i })).toBeDisabled();

    fireEvent.change(within(dialog).getByLabelText(/choose a location/i), {
      target: { value: 'store-b' },
    });
    expect(within(dialog).getByRole('button', { name: /update/i })).toBeEnabled();

    fireEvent.click(within(dialog).getByRole('button', { name: /update/i }));
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('update_staff_scoped', expect.objectContaining({
        sessionToken: 'session-1',
        args: expect.objectContaining({
          id: 'staff-1',
          assignment: expect.objectContaining({
            scope_type: 'location',
            scope_id: 'store-b',
          }),
        }),
      }));
    }, FAST_WAIT);
  });

  it('shows the approaching-limit banner at 16+ staff on Pro (C2.2)', async () => {
    vi.mocked(useSubscription).mockReturnValue({
      caps: makeSubscriptionCaps({ tier: 'pro', maxStaffUsers: 20, staffCount: 16 }),
      state: 'active',
      loading: false,
      refresh: vi.fn(),
    });
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    expect(screen.getByText(/nearing the Pro plan's 20-staff limit/i)).toBeInTheDocument();
    expect(screen.getByTestId('staff-quota-upgrade-btn')).toHaveTextContent(/upgrade to premium/i);
  });

  it('hides the approaching-limit banner on Premium below its 50-staff cap (C2.2)', async () => {
    vi.mocked(useSubscription).mockReturnValue({
      caps: makeSubscriptionCaps({ tier: 'premium', maxStaffUsers: 50, staffCount: 16 }),
      state: 'active',
      loading: false,
      refresh: vi.fn(),
    });
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    expect(screen.queryByText(/nearing the Pro plan's 20-staff limit/i)).not.toBeInTheDocument();
  });

  it('hides the approaching-limit banner below 80% threshold on Pro (C2.2)', async () => {
    vi.mocked(useSubscription).mockReturnValue({
      caps: makeSubscriptionCaps({ tier: 'pro', maxStaffUsers: 20, staffCount: 15 }),
      state: 'active',
      loading: false,
      refresh: vi.fn(),
    });
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    expect(screen.queryByText(/nearing the Pro plan's 20-staff limit/i)).not.toBeInTheDocument();
  });

  // ── ADR #35 D6: withheld identity + payroll off the edit form ─────
  //
  // The backend withholds national_id/tax_id from a caller without
  // `staff:read_identity`, so an empty field means "not yours to see", not
  // "nothing on file". Treating the two alike left an editor no way to save
  // except by typing a value for a document they could not read — which then
  // replaced the stored one. These cases pin the fix.

  it('saves an edit whose identity was withheld, without demanding or sending it', async () => {
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_staff_scoped') return Promise.resolve(SAMPLE_STAFF);
      if (cmd === 'list_roles_scoped') return Promise.resolve(SAMPLE_ROLES);
      if (cmd === 'update_staff_scoped') return Promise.resolve(SAMPLE_STAFF[0]);
      // What a caller WITHOUT staff:read_identity actually receives.
      if (cmd === 'get_staff_profile_scoped') {
        return Promise.resolve({
          ...SAMPLE_PROFILE,
          national_id: null,
          tax_id: null,
          identity_withheld: true,
        });
      }
      if (cmd === 'list_all_workspaces_scoped') return Promise.resolve([]);
      if (cmd === 'list_locations_scoped') return Promise.resolve([]);
      if (cmd === 'list_legal_entities_scoped') return Promise.resolve([]);
      if (cmd === 'get_brand_settings' || cmd === 'get_brand_settings_scoped') {
        return Promise.resolve({ primary_colour: '#4f46e5', logo_path: null, store_name: '' });
      }
      recordUnmatchedInvoke(cmd);
      return Promise.reject(new Error(`Unknown command: ${cmd}`));
    });

    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    fireEvent.click(screen.getByRole('button', { name: /edit.*jane smith/i }));
    const dialog = await screen.findByRole('dialog');
    await waitFor(() => {
      expect(within(dialog).getByLabelText('Date of Birth *')).toHaveValue('1990-05-14');
    }, FAST_WAIT);

    // The field stops reading as required and explains itself instead.
    const nationalId = within(dialog).getByLabelText('National ID (hidden)');
    expect(nationalId).toBeDisabled();
    expect(
      within(dialog).getByText(/do not have permission to view this member/i),
    ).toBeInTheDocument();

    // Saving needs no identity value typed in.
    fireEvent.click(within(dialog).getByRole('button', { name: /update/i }));
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('update_staff_scoped', expect.objectContaining({
        sessionToken: 'session-1',
        args: expect.objectContaining({ id: 'staff-1' }),
      }));
    }, FAST_WAIT);
    expect(within(dialog).queryByText(/national id is required/i)).not.toBeInTheDocument();

    // ... and the payload OMITS the withheld fields, so the backend preserves
    // the stored document rather than having it blanked.
    const call = invokeMock.mock.calls.find((c: unknown[]) => c[0] === 'update_staff_scoped');
    const profile = (call?.[1] as { args: { profile: Record<string, unknown> } }).args.profile;
    expect(profile).not.toHaveProperty('national_id');
    expect(profile).not.toHaveProperty('tax_id');
  });

  it('does not send payroll when editing, even though the profile carried an amount', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    fireEvent.click(screen.getByRole('button', { name: /edit.*jane smith/i }));
    const dialog = await screen.findByRole('dialog');
    await waitFor(() => {
      expect(within(dialog).getByLabelText('Date of Birth *')).toHaveValue('1990-05-14');
    }, FAST_WAIT);

    // The pay field is not on the edit form at all — a payroll surface owns it.
    expect(within(dialog).queryByLabelText('Monthly Take-Home Pay *')).not.toBeInTheDocument();

    // Saved through the shared popup's tagged control.
    fireEvent.click(within(dialog).getByTestId('staff-detail-save'));
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('update_staff_scoped', expect.objectContaining({
        sessionToken: 'session-1',
      }));
    }, FAST_WAIT);

    // SAMPLE_PROFILE carries 5_000_000: an edit must not echo a stale amount
    // back, or it would clobber a newer payroll change made in between.
    const call = invokeMock.mock.calls.find((c: unknown[]) => c[0] === 'update_staff_scoped');
    const profile = (call?.[1] as { args: { profile: Record<string, unknown> } }).args.profile;
    expect(profile).not.toHaveProperty('monthly_take_home_minor');
  });

  it('still collects payroll at creation', async () => {
    // The other half of the move: pay is collected once, when the member is
    // created, so the create form must still require and send it.
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    fireEvent.click(screen.getByRole('button', { name: /add staff/i }));
    const dialog = screen.getByRole('dialog');
    fireEvent.change(within(dialog).getByRole('textbox', { name: /username/i }), { target: { value: 'newuser' } });
    fireEvent.change(within(dialog).getByRole('textbox', { name: /display name/i }), { target: { value: 'New User' } });
    fireEvent.change(within(dialog).getByPlaceholderText(/enter pin/i), { target: { value: '1234' } });
    fireEvent.change(within(dialog).getByRole('combobox', { name: /^role/i }), { target: { value: 'role-staff' } });
    await fillRequiredProfile(dialog);

    fireEvent.click(within(dialog).getByTestId('staff-detail-save'));
    await waitFor(() => {
      const call = invokeMock.mock.calls.find((c: unknown[]) => c[0] === 'create_staff_scoped');
      const profile = (call?.[1] as { args: { profile: Record<string, unknown> } }).args.profile;
      expect(profile).toHaveProperty('monthly_take_home_minor');
      expect(profile['monthly_take_home_minor'] as number).toBeGreaterThan(0);
    }, FAST_WAIT);
  });

  // ── Button conformance (structural) ──────────────────────────────
  //
  // The standing brief for this surface: every action renders through the shared
  // Button and carries a stable kebab-case data-testid, so no test or e2e
  // locator has to match an English label a translation can change. These cases
  // are the evidence — a bare <button> shows up here as a missing `btn` class,
  // and an untagged control as a failed lookup.

  /** Shared Button renders `btn …`, or `btn--unstyled` where a screen keeps its
   *  own look. An unclothed <button> matches neither. */
  const expectSharedButton = (el: HTMLElement) =>
    expect(el.className).toMatch(/\bbtn(--|$)/);

  it('renders every staff action through the shared Button, tagged with a testid', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    expectSharedButton(screen.getByTestId('staff-back-btn'));
    expectSharedButton(screen.getByTestId('staff-add-btn'));
    expectSharedButton(screen.getByTestId('staff-edit-staff-1'));

    // Open staff-1 in edit drawer to verify drawer action buttons
    fireEvent.click(screen.getByTestId('staff-edit-staff-1'));
    await screen.findByRole('dialog');
    expectSharedButton(screen.getByTestId('staff-toggle-active-staff-1'));
    expectSharedButton(screen.getByTestId('staff-impersonate-staff-1'));
    fireEvent.click(screen.getByTestId('staff-detail-cancel'));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    // Restore is the SAME control in its other state, so its testid must not
    // move with the label — that is the whole point of tagging it here.
    fireEvent.click(screen.getByTestId('staff-edit-staff-2'));
    await screen.findByRole('dialog');
    expectSharedButton(screen.getByTestId('staff-toggle-active-staff-2'));
    fireEvent.click(screen.getByTestId('staff-detail-cancel'));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    // The tab strip is a shared control too, tagged per section.
    expect(screen.getByTestId('staff-tab-account')).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByTestId('staff-tab-roles')).toBeInTheDocument();

    // The back control is the only route off this sidebar-less page, so a tagged
    // element that does not navigate would be worse than no testid at all.
    fireEvent.click(screen.getByTestId('staff-back-btn'));
    await waitFor(() => {
      expect(setActiveWorkspaceMock).toHaveBeenCalledWith(null);
    });
  });

  it('opens and dismisses the drawer through the popup controls it renders', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    fireEvent.click(screen.getByTestId('staff-edit-staff-1'));
    const dialog = await screen.findByRole('dialog');
    await waitFor(() => {
      expect(within(dialog).getByLabelText('Date of Birth *')).toHaveValue('1990-05-14');
    }, FAST_WAIT);

    // Cancel closes the drawer without writing anything.
    fireEvent.click(within(dialog).getByTestId('staff-detail-cancel'));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument(), FAST_WAIT);
    expect(invokeMock).not.toHaveBeenCalledWith('update_staff_scoped', expect.anything());

    // The close control is the same tagged surface, reached twice so the drawer
    // is mounted fresh rather than reused.
    fireEvent.click(screen.getByTestId('staff-edit-staff-1'));
    const reopened = await screen.findByRole('dialog');
    fireEvent.click(within(reopened).getByTestId('settings-popup-close'));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument(), FAST_WAIT);
  });

  it('cancels a deactivation from the confirm dialog without writing', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    fireEvent.click(screen.getByTestId('staff-edit-staff-1'));
    fireEvent.click(await screen.findByTestId('staff-toggle-active-staff-1'));
    const dialog = await screen.findByRole('dialog');
    fireEvent.click(within(dialog).getByTestId('confirm-dialog-cancel'));

    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument(), FAST_WAIT);
    expect(invokeMock).not.toHaveBeenCalledWith('update_staff_scoped', expect.anything());
  });

  it('retries a failed load through the retry testid', async () => {
    let failedOnce = false;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_staff_scoped') {
        if (!failedOnce) {
          failedOnce = true;
          return Promise.reject(new Error('database is locked'));
        }
        return Promise.resolve(SAMPLE_STAFF);
      }
      if (cmd === 'list_roles_scoped') return Promise.resolve(SAMPLE_ROLES);
      if (cmd === 'list_all_workspaces_scoped') return Promise.resolve([]);
      if (cmd === 'get_brand_settings' || cmd === 'get_brand_settings_scoped') {
        return Promise.resolve({ primary_colour: '#4f46e5', logo_path: null, store_name: '' });
      }
      return Promise.resolve([]);
    });

    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);

    const retry = await screen.findByTestId('staff-retry-btn');
    expectSharedButton(retry);
    fireEvent.click(retry);

    await waitForTable();
    expect(screen.getByText('Jane Smith')).toBeInTheDocument();
  });

  it('starts impersonation through the row testid', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    fireEvent.click(screen.getByTestId('staff-edit-staff-1'));
    fireEvent.click(await screen.findByTestId('staff-impersonate-staff-1'));

    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('impersonate_user_scoped', {
        sessionToken: 'session-1',
        targetUserId: 'staff-1',
      });
    }, FAST_WAIT);
  });

  // ── Panel slide direction ─────────────────────────────────────────
  //
  // The slide itself is CSS (StaffManagementScreen.css) and
  // animationCompliance.test.ts holds it behind prefers-reduced-motion. What the
  // screen owns is the DIRECTION: the panel enters from the side the thumb
  // travelled towards. jsdom computes no animation, so the direction class is
  // the whole observable contract here — a wrong direction is invisible to every
  // other test in this file.

  const panelFor = (tab: "staff" | "roles") => document.getElementById(STAFF_TAB_IDS[tab].panel);

  it("does not slide a panel on first paint", async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    // Both panels sit on the bare class, so the page opens still: a panel that
    // arrived already carrying a direction would animate on load.
    expect(panelFor("staff")?.className).toBe("staff-mgmt-tabpanel");
    expect(panelFor("roles")?.className).toBe("staff-mgmt-tabpanel");
  });

  it("brings the incoming panel in from the right when the tab moves right", async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    fireEvent.click(screen.getByTestId("staff-tab-roles"));

    expect(panelFor("roles")?.className).toContain("staff-mgmt-tabpanel--from-right");
    expect(panelFor("roles")).not.toHaveAttribute("hidden");
    // The outgoing panel is hidden in the SAME commit, which is why the CSS
    // needs no exit animation: there is nothing left on screen to snap.
    expect(panelFor("staff")).toHaveAttribute("hidden");
  });

  it("brings the panel in from the left when the tab moves back", async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    fireEvent.click(screen.getByTestId("staff-tab-roles"));
    fireEvent.click(screen.getByTestId("staff-tab-account"));

    expect(panelFor("staff")?.className).toContain("staff-mgmt-tabpanel--from-left");
    expect(panelFor("roles")).toHaveAttribute("hidden");
  });

  // ── Roster interactions (stat row · toolbar · cards) ──────────────
  //
  // The table became cards plus a search/filter/sort toolbar. All three are
  // client-side over the loaded list — no IPC, no refetch — so each case below
  // asserts the rendered slice rather than the invoke log.

  /** Two members whose role order and name order disagree, for the sort case. */
  const ROLE_ORDER_STAFF = [
    { id: 'zoe', username: 'zoe', display_name: 'Zoe Adams', role_id: 'role-owner', role_name: 'owner', is_active: true, national_id_masked: '****', is_profile_complete: true, assignment: GLOBAL_ASSIGNMENT },
    { id: 'anna', username: 'anna', display_name: 'Anna Bell', role_id: 'role-staff', role_name: 'staff', is_active: true, national_id_masked: '****', is_profile_complete: true, assignment: GLOBAL_ASSIGNMENT },
  ];

  it('renders each member as a card with an avatar tile and a status pill', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    const janeCard = screen.getByTestId('staff-card-staff-1');
    // The avatar is the same ProductThumb the restaurant sidebar renders for a
    // user — a photo when the DTO's hash resolves, the initials tile otherwise,
    // and in both cases named for a screen reader.
    expect(within(janeCard).getByRole('img', { name: 'Jane Smith' })).toBeInTheDocument();
    // Status is the corner dot, and its accessible name is the word it replaced,
    // so the state is still announced rather than carried by colour alone.
    expect(within(janeCard).getByRole('img', { name: 'Active' })).toBeInTheDocument();
    expect(within(screen.getByTestId('staff-card-staff-2')).getByRole('img', { name: 'Inactive' })).toBeInTheDocument();
    // Username beside phone, workspace beneath them.
    expect(within(janeCard).getByText('jane')).toBeInTheDocument();
    expect(within(janeCard).getByText('+14155550111')).toBeInTheDocument();
    expect(within(janeCard).getByText('All')).toBeInTheDocument();
    // The stat row is the counts' single home now.
    expect(screen.getByTestId('staff-stat-total')).toHaveTextContent('2');
    expect(screen.getByTestId('staff-stat-active')).toHaveTextContent('1');
  });

  it('refreshes the Roles stat tile after a role is authored', async () => {
    // The shell loads `roles` once (its own listRolesScoped) and renders the
    // count as the fourth stat tile. The Roles panel keeps a SEPARATE copy and
    // re-reads it after every save — but nothing tells the shell, so the tile
    // keeps showing the pre-save number. Switching back to the Staff tab is
    // where an operator reads it.
    sessionPermissions.push('staff:manage_roles');
    const roles: unknown[] = [...SAMPLE_ROLES];
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_staff_scoped') return Promise.resolve(SAMPLE_STAFF);
      // A FRESH array per call, exactly as IPC delivers it: returning the same
      // mutable reference would let the shell's state alias this fixture and
      // re-read the pushed role without ever re-fetching — hiding the bug.
      if (cmd === 'list_roles_scoped') return Promise.resolve([...roles]);
      if (cmd === 'list_permission_keys_scoped') return Promise.resolve([]);
      if (cmd === 'create_role_scoped') {
        roles.push({ id: 'role-trainee', name: 'Trainee', description: '', permissions: [], is_builtin: false, reference_count: 0, holder_count: 0, grant_count: 0 });
        return Promise.resolve(roles[roles.length - 1]);
      }
      if (cmd === 'list_all_workspaces_scoped') return Promise.resolve([]);
      if (cmd === 'get_brand_settings' || cmd === 'get_brand_settings_scoped') {
        return Promise.resolve({ primary_colour: '#4f46e5', logo_path: null, store_name: '' });
      }
      return Promise.resolve([]);
    });
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    // The tile starts at the loaded role count (six fixtures).
    expect(screen.getByTestId('staff-stat-roles')).toHaveTextContent(String(SAMPLE_ROLES.length));

    fireEvent.click(screen.getByRole('tab', { name: 'Roles' }));
    await waitFor(() => expect(document.querySelector('.role-authoring')).not.toBeNull());
    fireEvent.click(screen.getByTestId('staff-add-role-btn'));
    fireEvent.change(screen.getByLabelText('Role name'), { target: { value: 'Trainee' } });
    fireEvent.click(screen.getByTestId('settings-popup-save'));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('create_role_scoped', expect.anything()), FAST_WAIT);

    // Back on the Staff tab the tile must agree with the panel it just changed.
    fireEvent.click(screen.getByRole('tab', { name: 'Staff' }));
    await waitFor(
      () => expect(screen.getByTestId('staff-stat-roles')).toHaveTextContent(String(SAMPLE_ROLES.length + 1)),
      FAST_WAIT,
    );
  });

  it('searches across name, username and masked id', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    fireEvent.change(screen.getByTestId('staff-search'), { target: { value: 'john' } });
    expect(screen.getByTestId('staff-card-staff-2')).toBeInTheDocument();
    expect(screen.queryByTestId('staff-card-staff-1')).not.toBeInTheDocument();

    // The masked id is searchable too: a manager often holds the number rather
    // than the name, and that is the field they would paste.
    fireEvent.change(screen.getByTestId('staff-search'), { target: { value: '6789' } });
    expect(screen.getByTestId('staff-card-staff-1')).toBeInTheDocument();
    expect(screen.queryByTestId('staff-card-staff-2')).not.toBeInTheDocument();
  });

  it('filters by status, and says so when nothing matches', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    fireEvent.click(screen.getByTestId('staff-filter-inactive'));
    expect(screen.getByTestId('staff-card-staff-2')).toBeInTheDocument();
    expect(screen.queryByTestId('staff-card-staff-1')).not.toBeInTheDocument();

    // An empty result has to be STATED: an empty grid would read as "this store
    // has no staff", which is a different and much worse claim.
    fireEvent.change(screen.getByTestId('staff-search'), { target: { value: 'nobody' } });
    expect(screen.getByText(/no staff match your search/i)).toBeInTheDocument();
  });

  it('orders by role by default and by name on demand', async () => {
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_staff_scoped') return Promise.resolve(ROLE_ORDER_STAFF);
      if (cmd === 'list_roles_scoped') return Promise.resolve(SAMPLE_ROLES);
      if (cmd === 'list_all_workspaces_scoped') return Promise.resolve([]);
      if (cmd === 'get_brand_settings' || cmd === 'get_brand_settings_scoped') {
        return Promise.resolve({ primary_colour: '#4f46e5', logo_path: null, store_name: '' });
      }
      return Promise.resolve([]);
    });
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    const order = () => screen.getAllByTestId(/^staff-card-/).map((el) => el.getAttribute('data-testid'));
    // Zoe holds owner and Anna holds staff, so role order puts Zoe first while
    // name order reverses them — the two orders are distinguishable.
    expect(order()).toEqual(['staff-card-zoe', 'staff-card-anna']);

    fireEvent.change(screen.getByTestId('staff-sort'), { target: { value: 'name' } });
    expect(order()).toEqual(['staff-card-anna', 'staff-card-zoe']);
  });

  it('sorts by role hierarchy and oldest one first with group dividers', async () => {
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_staff_scoped') {
        return Promise.resolve([
          { id: 'mgr-young', username: 'mgr2', display_name: 'Bob Manager', role_id: 'role-manager', role_name: 'manager', is_active: true, national_id_masked: '****', is_profile_complete: true, assignment: GLOBAL_ASSIGNMENT, created_at: '2026-03-01T10:00:00Z' },
          { id: 'admin-1', username: 'admin1', display_name: 'Alice Admin', role_id: 'role-admin', role_name: 'admin', is_active: true, national_id_masked: '****', is_profile_complete: true, assignment: GLOBAL_ASSIGNMENT, created_at: '2026-01-01T10:00:00Z' },
          { id: 'owner-1', username: 'owner1', display_name: 'Zack Owner', role_id: 'role-owner', role_name: 'owner', is_active: true, national_id_masked: '****', is_profile_complete: true, assignment: GLOBAL_ASSIGNMENT, created_at: '2026-05-01T10:00:00Z' },
          { id: 'mgr-old', username: 'mgr1', display_name: 'Charlie Manager', role_id: 'role-manager', role_name: 'manager', is_active: true, national_id_masked: '****', is_profile_complete: true, assignment: GLOBAL_ASSIGNMENT, created_at: '2026-02-01T10:00:00Z' },
        ]);
      }
      if (cmd === 'list_roles_scoped') return Promise.resolve(SAMPLE_ROLES);
      if (cmd === 'list_all_workspaces_scoped') return Promise.resolve([]);
      if (cmd === 'list_locations_scoped') return Promise.resolve([]);
      if (cmd === 'get_store_appearance') {
        return Promise.resolve({ primary_colour: '#4f46e5', logo_path: null, store_name: '' });
      }
      return Promise.resolve([]);
    });

    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    const order = () => screen.getAllByTestId(/^staff-card-/).map((el) => el.getAttribute('data-testid'));
    // Role hierarchy: owner (Zack) -> admin (Alice) -> manager (Charlie was created 2026-02-01 before Bob 2026-03-01)
    expect(order()).toEqual([
      'staff-card-owner-1',
      'staff-card-admin-1',
      'staff-card-mgr-old',
      'staff-card-mgr-young',
    ]);

    // Role section headers exist
    expect(screen.getByRole('heading', { level: 3, name: 'owner' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 3, name: 'admin' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 3, name: 'manager' })).toBeInTheDocument();
  });
});

// ── Trash (staff:delete · 90-day retention) ──────────────────────────
//
// The tab, the card's Delete action and both Restore actions hang off ONE
// grant, so this suite runs with it added and the suite above runs without it:
// the pair is what proves the gate, not just the surface.
describe('StaffManagementScreen trash', () => {
  const openTrash = async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    fireEvent.click(screen.getByRole('tab', { name: 'Trash' }));
    return screen.findByTestId('staff-trash-staff-list', undefined, FAST_WAIT);
  };

  it('hides the Trash tab, and the card Delete action, without staff:delete', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    expect(screen.queryByRole('tab', { name: 'Trash' })).not.toBeInTheDocument();
    // staff-2 is inactive, so the only reason its Delete action is absent is
    // the missing grant -- a filter that hid it for everyone would pass this
    // test and fail the one below.
    fireEvent.click(screen.getByTestId('staff-edit-staff-2'));
    await screen.findByRole('dialog');
    expect(screen.queryByTestId('staff-delete-staff-2')).not.toBeInTheDocument();
    expect(invokeMock).not.toHaveBeenCalledWith('list_staff_trash_scoped', expect.anything());
  });

  it('lists deleted staff and roles with the days left, and runs the sweep on open', async () => {
    sessionPermissions.push('staff:delete');
    await openTrash();

    // Opening the tab is what runs the retention sweep, so both reads happen.
    expect(invokeMock).toHaveBeenCalledWith('list_staff_trash_scoped', { sessionToken: 'session-1' });
    expect(invokeMock).toHaveBeenCalledWith('list_role_trash_scoped', { sessionToken: 'session-1' });

    const row = screen.getByTestId('staff-trash-staff-2');
    expect(within(row).getByText('John Doe')).toBeInTheDocument();
    // 90-day window minus the 40 days the fixture is old.
    expect(within(row).getByText('50 days before permanent deletion')).toBeInTheDocument();
    expect(screen.getByTestId('staff-trash-role-night-manager')).toHaveTextContent('Night Manager');

    // The phone tier's two-column grid (StaffManagementScreen.css, the 600px
    // @container block) rests on the row being [who][days][Restore] with the
    // days span and the button as DIRECT children: it gives the who block both
    // columns, then puts days in column 1 and Restore in column 2. Move either
    // into the who block and the button silently loses its right edge at phone
    // widths — a layout the jsdom suite cannot see, so the structure it depends
    // on is asserted here instead.
    for (const r of [row, screen.getByTestId('staff-trash-role-night-manager')]) {
      const days = r.querySelector('.staff-mgmt-trash-days');
      expect(days).not.toBeNull();
      expect(days?.parentElement).toBe(r);
      const restore = within(r).getByRole('button', { name: /^Restore/ });
      expect(restore.parentElement).toBe(r);
    }
  });

  it('says the trash is empty rather than rendering an empty list', async () => {
    sessionPermissions.push('staff:delete');
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_staff_scoped') return Promise.resolve(SAMPLE_STAFF);
      if (cmd === 'list_roles_scoped') return Promise.resolve(SAMPLE_ROLES);
      if (cmd === 'list_staff_trash_scoped') return Promise.resolve([]);
      if (cmd === 'list_role_trash_scoped') return Promise.resolve([]);
      if (cmd === 'list_all_workspaces_scoped') return Promise.resolve([]);
      if (cmd === 'list_locations_scoped') return Promise.resolve(SAMPLE_BRANCHES);
      if (cmd === 'get_brand_settings' || cmd === 'get_brand_settings_scoped') {
        return Promise.resolve({ primary_colour: '#4f46e5', logo_path: null, store_name: '' });
      }
      recordUnmatchedInvoke(cmd);
      return Promise.reject(new Error(`Unknown command: ${cmd}`));
    });
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    fireEvent.click(screen.getByRole('tab', { name: 'Trash' }));

    expect(await screen.findByTestId('staff-trash-empty', undefined, FAST_WAIT)).toHaveTextContent('Nothing in the trash');
  });

  // A double tap on Restore must not send the restore twice.
  //
  // The case above proves the SEQUENTIAL shape -- one click, then the call. It cannot prove
  // the double tap, because React commits `busy` on its next render, after the second
  // dispatch. SHAPE 3 (round 139) sends both inside ONE act() batch.
  //
  // This arm is worth pinning even though the backend happens to defend it, because the
  // defence is SUBTLE and easy to lose. `restore_user` is a compare-and-set:
  //   UPDATE users SET deleted_at = NULL ... WHERE id = ?2 AND deleted_at IS NOT NULL
  //     AND purged_at IS NULL AND deleted_at >= ?3        -- staff.rs:831-841
  // and `rows == 0` returns NotFound. So the second call finds `deleted_at IS NULL` and is
  // refused -- no row is restored twice. But the UI's `busy` guard is what keeps the round
  // trip from being spent at all, and the assertion below is what would fail if someone
  // later relaxed that WHERE clause, which is exactly the change the doc comment at
  // staff.rs:815-826 invites a reader to consider making.
  it('sends one restore call for a double tap while the first is in flight', async () => {
    sessionPermissions.push('staff:delete');
    let releaseRestore: ((v: unknown) => void) | undefined;
    const held = new Promise((resolve) => { releaseRestore = resolve; });
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'restore_staff_scoped') return held as never;
      if (cmd === 'list_staff_scoped') return Promise.resolve(SAMPLE_STAFF);
      if (cmd === 'list_staff_trash_scoped') return Promise.resolve(TRASHED_STAFF);
      if (cmd === 'list_role_trash_scoped') return Promise.resolve([]);
      if (cmd === 'list_roles_scoped') return Promise.resolve(SAMPLE_ROLES);
      if (cmd === 'list_all_workspaces_scoped') return Promise.resolve([]);
      if (cmd === 'list_locations_scoped') return Promise.resolve(SAMPLE_BRANCHES);
      if (cmd === 'get_brand_settings' || cmd === 'get_brand_settings_scoped') {
        return Promise.resolve({ primary_colour: '#4f46e5', logo_path: null, store_name: '' });
      }
      recordUnmatchedInvoke(cmd);
      return Promise.reject(new Error(`Unknown command: ${cmd}`));
    });
    await openTrash();

    const restoreBtn = screen.getByTestId('staff-trash-restore-staff-2');
    await act(async () => {
      fireEvent.click(restoreBtn);
      // The disabled flag React set is not yet authoritative for a live double tap;
      // dropping it sends the second click to the handler the way a real one would.
      restoreBtn.removeAttribute('disabled');
      fireEvent.click(restoreBtn);
    });

    const restoreCalls = invokeMock.mock.calls.filter((c: unknown[]) => c[0] === 'restore_staff_scoped');
    expect(
      restoreCalls.length,
      'a double tap spent two restore round trips; the backend CAS absorbs the replay, so ' +
        'this pins that the UI guard is what keeps the second call from being made at all',
    ).toBe(1);

    releaseRestore?.({ id: 'staff-2' });
    await act(async () => { await held; });
  });
  it('restores a trashed member, who returns to the roster inactive', async () => {
    sessionPermissions.push('staff:delete');
    await openTrash();

    fireEvent.click(screen.getByTestId('staff-trash-restore-staff-2'));
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('restore_staff_scoped', { sessionToken: 'session-1', id: 'staff-2' });
    }, FAST_WAIT);
    // The live lists are reloaded, so the roster cannot keep showing a member
    // the backend has moved.
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('list_staff_scoped', { sessionToken: 'session-1' }), FAST_WAIT);
  });

  it('re-reads the Roles panel list after a staff create changes a holder count', async () => {
    // The same one-ring-short shape as the restore case, reached from the other
    // side: creating a member changes the holder_count the Roles panel renders
    // on that role's row, and the drawer's onSaved reloads only the SHELL. The
    // panel's row would keep the pre-create number until a remount.
    sessionPermissions.push('staff:manage_roles');
    // An AUTHORED row on purpose: the holder-count label renders only inside
    // the non-builtin action block, so a preset row would make this pass
    // vacuously — the label would be absent no matter what the count was.
    const roleStaff = {
      id: 'role-trainee', name: 'Trainee', description: 'Trainee', permissions: [],
      is_builtin: false, reference_count: 0, holder_count: 0, grant_count: 0,
    };
    // A taxonomy role must be present too, or the drawer's role dropdown
    // renders nothing (taxonomyRoles filters to the five presets).
    const taxonomyStaff = {
      id: 'role-staff', name: 'Staff', description: 'Staff', permissions: [],
      is_builtin: true, reference_count: 1, holder_count: 0, grant_count: 0,
    };
    const roleList = () => [{ ...taxonomyStaff }, { ...roleStaff }];
    let created = false;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_staff_scoped') return Promise.resolve(SAMPLE_STAFF);
      if (cmd === 'list_roles_scoped') {
        return Promise.resolve(roleList().map((r) => ({ ...r, holder_count: created ? 1 : 0 })));
      }
      if (cmd === 'list_permission_keys_scoped') return Promise.resolve([]);
      if (cmd === 'create_staff_scoped') {
        created = true;
        return Promise.resolve({ ...SAMPLE_STAFF[0], id: 'staff-9' });
      }
      if (cmd === 'list_all_workspaces_scoped') return Promise.resolve([]);
      if (cmd === 'list_locations_scoped') return Promise.resolve(SAMPLE_BRANCHES);
      if (cmd === 'get_brand_settings' || cmd === 'get_brand_settings_scoped') {
        return Promise.resolve({ primary_colour: '#4f46e5', logo_path: null, store_name: '' });
      }
      recordUnmatchedInvoke(cmd);
      return Promise.reject(new Error(`Unknown command: ${cmd}`));
    });
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    // Mount the panel first so the later read cannot be its mount-time fetch.
    fireEvent.click(screen.getByRole('tab', { name: 'Roles' }));
    await waitFor(() => expect(document.querySelector('.role-authoring')).not.toBeNull(), FAST_WAIT);
    fireEvent.click(screen.getByRole('tab', { name: 'Staff' }));

    fireEvent.click(screen.getByRole('button', { name: /add staff/i }));
    const dialog = screen.getByRole('dialog');
    fireEvent.change(within(dialog).getByRole('textbox', { name: /username/i }), { target: { value: 'newuser' } });
    fireEvent.change(within(dialog).getByRole('textbox', { name: /display name/i }), { target: { value: 'New User' } });
    fireEvent.change(within(dialog).getByPlaceholderText(/enter pin/i), { target: { value: '1234' } });
    fireEvent.change(within(dialog).getByRole('combobox', { name: /^role/i }), { target: { value: 'role-staff' } });
    await fillRequiredProfile(dialog);
    fireEvent.click(within(dialog).getByRole('button', { name: /create/i }));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('create_staff_scoped', expect.anything()), FAST_WAIT);

    // Back on Roles, no remount: the row must state the NEW holder count.
    fireEvent.click(screen.getByRole('tab', { name: 'Roles' }));
    await waitFor(() => expect(screen.getByText('Used by 1 account')).toBeInTheDocument(), FAST_WAIT);
  });

  it('re-reads the Roles panel list after a restore, without remounting the panel', async () => {
    // The panel keeps its OWN role list (it must — the two tabs share one
    // component so switching does not remount it). A restore therefore has to
    // reach the panel, not just the shell: reloading only the shell leaves the
    // Roles tab showing the list as it was while the role sat in the trash, so
    // the operator reads "restore failed" and may restore twice. The role is
    // absent from the panel's list BEFORE the restore, which is what makes the
    // assertion below a real re-read rather than a first fetch.
    sessionPermissions.push('staff:delete');
    const restored = TRASHED_ROLES[0]!;
    const withoutTrashed = SAMPLE_ROLES.filter((r) => r.id !== restored.id);
    let roleIsLive = false;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_staff_scoped') return Promise.resolve(SAMPLE_STAFF);
      // Fresh array per call, as IPC delivers: aliasing a shared fixture would
      // let the panel "see" the restore through the same mutable reference.
      if (cmd === 'list_roles_scoped') {
        return Promise.resolve(roleIsLive ? [...withoutTrashed, restored] : [...withoutTrashed]);
      }
      if (cmd === 'list_permission_keys_scoped') return Promise.resolve([]);
      if (cmd === 'list_staff_trash_scoped') return Promise.resolve(TRASHED_STAFF);
      if (cmd === 'list_role_trash_scoped') return Promise.resolve(TRASHED_ROLES);
      if (cmd === 'restore_role_scoped') {
        roleIsLive = true;
        return Promise.resolve(restored);
      }
      if (cmd === 'list_all_workspaces_scoped') return Promise.resolve([]);
      if (cmd === 'list_locations_scoped') return Promise.resolve(SAMPLE_BRANCHES);
      if (cmd === 'get_brand_settings' || cmd === 'get_brand_settings_scoped') {
        return Promise.resolve({ primary_colour: '#4f46e5', logo_path: null, store_name: '' });
      }
      recordUnmatchedInvoke(cmd);
      return Promise.reject(new Error(`Unknown command: ${cmd}`));
    });
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    // Mount the panel by visiting Roles, so the later assertion cannot be
    // satisfied by the mount-time fetch.
    fireEvent.click(screen.getByRole('tab', { name: 'Roles' }));
    // queryBy, not getBy: getBy THROWS when the role is absent, so a waitFor
    // around it can never resolve and always times out.
    await waitFor(() => expect(document.querySelector('.role-authoring')).not.toBeNull(), FAST_WAIT);
    expect(screen.queryByText('Night Manager')).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('tab', { name: 'Trash' }));
    fireEvent.click(await screen.findByTestId('staff-trash-restore-role-night-manager', undefined, FAST_WAIT));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('restore_role_scoped', expect.anything()), FAST_WAIT);

    // Back on Roles — NO remount (same component, same mounted panel).
    fireEvent.click(screen.getByRole('tab', { name: 'Roles' }));
    await waitFor(() => expect(screen.getByText('Night Manager')).toBeInTheDocument(), FAST_WAIT);
  });

  it('restores a trashed role, and reloads the shell role list it feeds', async () => {
    sessionPermissions.push('staff:delete');
    await openTrash();

    const loadsBefore = invokeMock.mock.calls.filter(([c]: unknown[]) => c === 'list_roles_scoped').length;
    fireEvent.click(screen.getByTestId('staff-trash-restore-role-night-manager'));
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('restore_role_scoped', { sessionToken: 'session-1', id: 'role-night-manager' });
    }, FAST_WAIT);
    // A restored role is live again: the shell's list — the one the "Roles"
    // stat tile counts — must be re-read, or the tile keeps the count from
    // before the restore. The staff half asserts the same through onRestored.
    await waitFor(
      () =>
        expect(
          invokeMock.mock.calls.filter(([c]: unknown[]) => c === 'list_roles_scoped').length,
        ).toBeGreaterThan(loadsBefore),
      FAST_WAIT,
    );
  });

  it('moves an INACTIVE member to the trash only after confirmation', async () => {
    sessionPermissions.push('staff:delete');
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    // Open active member in drawer: an active member carries no Delete action at all:
    // the backend refuses one, so the button states the rule instead of the dialog failing.
    fireEvent.click(screen.getByTestId('staff-edit-staff-1'));
    await screen.findByRole('dialog');
    expect(screen.queryByTestId('staff-delete-staff-1')).not.toBeInTheDocument();
    fireEvent.click(screen.getByTestId('staff-detail-cancel'));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    // Open inactive member in drawer and click Delete
    fireEvent.click(screen.getByTestId('staff-edit-staff-2'));
    fireEvent.click(await screen.findByTestId('staff-delete-staff-2'));
    const dialog = await screen.findByRole('dialog');
    expect(dialog).toHaveTextContent('Delete staff member?');
    expect(dialog).toHaveTextContent('John Doe');

    // Cancelling writes nothing.
    fireEvent.click(within(dialog).getByTestId('confirm-dialog-cancel'));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument(), FAST_WAIT);
    expect(invokeMock).not.toHaveBeenCalledWith('delete_staff_scoped', expect.anything());

    fireEvent.click(screen.getByTestId('staff-edit-staff-2'));
    fireEvent.click(await screen.findByTestId('staff-delete-staff-2'));
    fireEvent.click(within(await screen.findByRole('dialog')).getByTestId('confirm-dialog-confirm'));
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('delete_staff_scoped', { sessionToken: 'session-1', id: 'staff-2' });
    }, FAST_WAIT);
  });
});


// ── A double click on Confirm Delete must not send the delete twice ────
//
// `deleteStaffScoped` reaches `soft_delete_user`, a compare-and-set on `deleted_at IS
// NULL` (db/staff.rs:830-840). The replay is therefore REFUSED with "this member is
// already in the trash", and `confirmDelete`'s bare `catch {}` throws that away and toasts
// `staff-delete-failed` — so the operator is told the delete failed on a member who is
// already gone from every list and recoverable only from the Trash tab.
it('sends one delete when the confirm is clicked twice while the first is in flight', async () => {
  sessionPermissions.push('staff:delete');
  let releaseDelete: (() => void) | undefined;
  invokeMock.mockImplementation(((cmd: string) => {
    if (cmd === 'delete_staff_scoped') {
      return new Promise((resolve) => { releaseDelete = () => resolve(null); });
    }
    return defaultInvokeTable(cmd);
  }) as never);

  renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
  await waitForTable();

  fireEvent.click(screen.getByTestId('staff-edit-staff-2'));
  await screen.findByRole('dialog');
  fireEvent.click(await screen.findByTestId('staff-delete-staff-2'));
  const confirm = within(await screen.findByRole('dialog')).getByTestId('confirm-dialog-confirm');

  // fireEvent twice inside one act(): `userEvent.click` awaits its own act(), which flushes
  // the pending chain, so the first delete would have settled and the clicks would never
  // overlap. The disabled attribute is dropped so the ref is what is measured, not the DOM.
  await act(async () => {
    fireEvent.click(confirm);
    confirm.removeAttribute('disabled');
    fireEvent.click(confirm);
  });

  const calls = invokeMock.mock.calls.filter(([c]: unknown[]) => c === 'delete_staff_scoped');
  expect(
    calls.length,
    'a double click on Confirm Delete sent the delete twice; the CAS refuses the replay ' +
      'and the operator is told it failed after the member was trashed',
  ).toBe(1);

  releaseDelete?.();
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument(), FAST_WAIT);
});

// ── Feedback paths and route entry (unpinned until these cases) ───────
//
// The suite above pins every IPC payload, every gate and every rendered
// slice — and none of the OUTCOMES the operator is told about. A mutation
// run (drop the call, swap the toast key, no-op the retry) left all 54 of
// those cases green, so each case below exists because its own mutation
// did not. Nothing here re-asserts a payload the suite already holds.

/** A quota rejection shaped exactly as the IPC boundary delivers it. */
function quotaRejection(command: string): Error {
  return new Error(
    `Error invoking remote method '${command}': Error: ` +
      JSON.stringify({
        kind: 'core',
        subKind: 'subscriptionLimitExceeded',
        message: 'Your Free tier allows maximum 1 staff users. You currently have 1. Upgrade to add more.',
      }),
  );
}

describe('StaffManagementScreen feedback and route entry', () => {
  it('opens on Roles from a #/roles deep link, without a click', async () => {
    // The tab IS the route. A bookmark, a restore, or the browser's Back
    // button all arrive here with no click handler in the path, so the
    // initial tab has to come from the hash.
    //
    // replaceState, not a hash ASSIGNMENT: jsdom fires a hashchange for the
    // assignment, and the screen's own listener would then set the tab —
    // which is precisely the path this case is NOT about, and which masks a
    // broken initial read entirely.
    window.history.replaceState(null, '', '#/roles');

    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);

    await waitFor(() => expect(document.querySelector('.role-authoring')).not.toBeNull(), FAST_WAIT);
    expect(screen.getByRole('tab', { name: 'Roles' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByTestId('staff-add-role-btn')).toBeInTheDocument();
    // The Staff action did not come along for the ride.
    expect(screen.queryByRole('button', { name: /add staff/i })).not.toBeInTheDocument();
  });

  it('records the impersonation session the row action started', async () => {
    // The screen's call is the REQUEST; the operator is not impersonating
    // anyone until the minted token is recorded with the provider. Asserting
    // only that `impersonate_user_scoped` was invoked passes even when the
    // result is thrown away, so the session itself is what is read here.
    const probe: { target: string | null; name: string | null } = { target: null, name: null };
    function ImpersonationProbe() {
      const active = useImpersonation().active;
      probe.target = active?.targetUserId ?? null;
      probe.name = active?.targetDisplayName ?? null;
      return null;
    }

    renderWithProvidersSync(
      <ImpersonationProvider>
        <StaffManagementScreen />
        <ImpersonationProbe />
      </ImpersonationProvider>,
      staffFtl,
    );
    await waitForTable();

    fireEvent.click(screen.getByTestId('staff-edit-staff-1'));
    fireEvent.click(await screen.findByTestId('staff-impersonate-staff-1'));

    await waitFor(() => expect(probe.target).toBe('staff-1'), FAST_WAIT);
    // The banner names the target, so the name is part of the recorded
    // session, not decoration the caller may drop.
    expect(probe.name).toBe('Jane Smith');
  });

  it('tells the operator who is now being impersonated', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    fireEvent.click(screen.getByTestId('staff-edit-staff-1'));
    fireEvent.click(await screen.findByTestId('staff-impersonate-staff-1'));

    // The failure copy and the success copy are both "impersonation"
    // messages, so a swapped key still renders a plausible sentence; the
    // member's name and the success type are what separate them.
    await waitFor(() => {
      expect(document.querySelector('.toast--success')?.textContent).toContain('Now impersonating Jane Smith');
    }, FAST_WAIT);
  });

  it('says a member was deactivated, not restored', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    fireEvent.click(screen.getByTestId('staff-edit-staff-1'));
    fireEvent.click(await screen.findByTestId('staff-toggle-active-staff-1'));
    fireEvent.click(within(await screen.findByRole('dialog')).getByTestId('confirm-dialog-confirm'));

    // Both toasts name the member and differ only in the verb, which is
    // exactly the pair a wrong ternary swaps silently.
    await waitFor(() => {
      expect(document.querySelector('.toast--success')?.textContent).toContain('Jane Smith deactivated');
    }, FAST_WAIT);
  });

  it('says a deleted member moved to the trash, not that they were restored', async () => {
    sessionPermissions.push('staff:delete');
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    fireEvent.click(screen.getByTestId('staff-edit-staff-2'));
    fireEvent.click(await screen.findByTestId('staff-delete-staff-2'));
    fireEvent.click(within(await screen.findByRole('dialog')).getByTestId('confirm-dialog-confirm'));

    await waitFor(() => {
      expect(document.querySelector('.toast--success')?.textContent).toContain('John Doe moved to the trash');
    }, FAST_WAIT);
  });

  it('clears the quota banner once a later reactivation succeeds', async () => {
    // The cap is a snapshot, not a property of the account: a refused
    // reactivation followed by a successful one means the banner is stale.
    // Without the clear it stands there telling the operator the plan still
    // blocks an action that just worked.
    let attempts = 0;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'update_staff_scoped') {
        attempts += 1;
        if (attempts === 1) return Promise.reject(quotaRejection('update_staff_scoped'));
        return Promise.resolve(SAMPLE_STAFF[0]);
      }
      return defaultInvokeTable(cmd);
    });

    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    fireEvent.click(screen.getByTestId('staff-edit-staff-2'));
    fireEvent.click(await screen.findByTestId('staff-toggle-active-staff-2'));
    await screen.findByTestId('staff-quota-blocked-banner', undefined, FAST_WAIT);

    fireEvent.click(screen.getByTestId('staff-edit-staff-2'));
    fireEvent.click(await screen.findByTestId('staff-toggle-active-staff-2'));
    await waitFor(() => {
      expect(screen.queryByTestId('staff-quota-blocked-banner')).not.toBeInTheDocument();
    }, FAST_WAIT);
  });

  it('points the refused-reactivation CTA at the Plus pricing card', async () => {
    // The banner's copy is the same for every tier, so the DESTINATION is
    // the only place the target tier is stated. A wrong anchor lands the
    // owner on a card they cannot buy.
    const openSpy = vi.spyOn(window, 'open').mockImplementation(() => null);
    try {
      invokeMock.mockImplementation((cmd: string) => {
        if (cmd === 'update_staff_scoped') return Promise.reject(quotaRejection('update_staff_scoped'));
        return defaultInvokeTable(cmd);
      });

      renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
      await waitForTable();

      fireEvent.click(screen.getByTestId('staff-edit-staff-2'));
      fireEvent.click(await screen.findByTestId('staff-toggle-active-staff-2'));
      const cta = await screen.findByTestId('staff-quota-blocked-upgrade-btn', undefined, FAST_WAIT);
      fireEvent.click(cta);

      expect(openSpy).toHaveBeenCalledWith(
        expect.stringContaining('/pricing/#plus'),
        '_blank',
        expect.any(String),
      );
    } finally {
      openSpy.mockRestore();
    }
  });

  it('points the drawer quota CTA at the Plus pricing card', async () => {
    const openSpy = vi.spyOn(window, 'open').mockImplementation(() => null);
    try {
      invokeMock.mockImplementation((cmd: string) => {
        if (cmd === 'create_staff_scoped') return Promise.reject(quotaRejection('create_staff_scoped'));
        return defaultInvokeTable(cmd);
      });

      renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
      await waitForTable();

      fireEvent.click(screen.getByRole('button', { name: /add staff/i }));
      const dialog = screen.getByRole('dialog');
      fireEvent.change(within(dialog).getByRole('textbox', { name: /username/i }), { target: { value: 'newuser' } });
      fireEvent.change(within(dialog).getByRole('textbox', { name: /display name/i }), { target: { value: 'New User' } });
      fireEvent.change(within(dialog).getByPlaceholderText(/enter pin/i), { target: { value: '1234' } });
      fireEvent.change(within(dialog).getByRole('combobox', { name: /^role/i }), { target: { value: 'role-staff' } });
      await fillRequiredProfile(dialog);
      fireEvent.click(within(dialog).getByRole('button', { name: /create/i }));

      const cta = await within(dialog).findByTestId('staff-drawer-upgrade-btn', undefined, FAST_WAIT);
      fireEvent.click(cta);

      expect(openSpy).toHaveBeenCalledWith(
        expect.stringContaining('/pricing/#plus'),
        '_blank',
        expect.any(String),
      );
    } finally {
      openSpy.mockRestore();
    }
  });

  it('still renders the roster, and names the failure, when the workspace read fails', async () => {
    // STAFF-08: the workspace name map is decoration on the cards; the staff
    // list is the page. A failed secondary read must degrade to a notice,
    // never to an empty or error screen.
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_all_workspaces_scoped') return Promise.reject(new Error('boom'));
      if (cmd === 'list_locations_scoped') return Promise.reject(new Error('boom'));
      return defaultInvokeTable(cmd);
    });

    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    expect(screen.getByTestId('staff-card-staff-1')).toBeInTheDocument();
    expect(screen.getByText(/workspace data unavailable/i)).toBeInTheDocument();
    expect(screen.getByText(/staff data below is still current/i)).toBeInTheDocument();
  });

  it('retries a failed trash load through the retry testid', async () => {
    // The live roster has its retry pinned above; the Trash tab has its own
    // read and its own retry, and a no-op there leaves the operator staring
    // at an error card with a button that does nothing.
    sessionPermissions.push('staff:delete');
    let failedOnce = false;
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'list_staff_trash_scoped') {
        if (!failedOnce) {
          failedOnce = true;
          return Promise.reject(new Error('database is locked'));
        }
        return Promise.resolve(TRASHED_STAFF);
      }
      return defaultInvokeTable(cmd);
    });

    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    fireEvent.click(screen.getByRole('tab', { name: 'Trash' }));

    // The failure is stated as a retryable error, not as an empty trash.
    const retry = await screen.findByTestId('staff-trash-retry-btn', undefined, FAST_WAIT);
    expect(retry.className).toMatch(/\bbtn(--|$)/);
    expect(screen.queryByTestId('staff-trash-empty')).not.toBeInTheDocument();

    fireEvent.click(retry);

    expect(await screen.findByTestId('staff-trash-staff-2', undefined, FAST_WAIT)).toBeInTheDocument();
    expect(screen.queryByTestId('staff-trash-retry-btn')).not.toBeInTheDocument();
  });

  it('says so when a trash restore is refused', async () => {
    // A refused restore leaves the row exactly where it was, so the toast is
    // the only thing that distinguishes "it worked" from "the backend said
    // no" — and the operator's next move depends on which it was.
    sessionPermissions.push('staff:delete');
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'restore_staff_scoped') return Promise.reject(new Error('refused'));
      return defaultInvokeTable(cmd);
    });

    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    fireEvent.click(screen.getByRole('tab', { name: 'Trash' }));
    fireEvent.click(await screen.findByTestId('staff-trash-restore-staff-2', undefined, FAST_WAIT));

    await waitFor(() => {
      expect(document.querySelector('.toast--error')?.textContent).toContain('Could not restore. Try again.');
    }, FAST_WAIT);
  });

  it('reports a failed activation as a save failure', async () => {
    // Not every refusal is a quota refusal. The quota branch above must not
    // have swallowed the generic one: an account that fails to switch on for
    // any other reason still has to say so.
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'update_staff_scoped') return Promise.reject(new Error('boom'));
      return defaultInvokeTable(cmd);
    });

    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    fireEvent.click(screen.getByTestId('staff-edit-staff-2'));
    fireEvent.click(await screen.findByTestId('staff-toggle-active-staff-2'));

    await waitFor(() => {
      expect(document.querySelector('.toast--error')?.textContent).toContain('Failed to save staff member');
    }, FAST_WAIT);
  });

  it('reports a failed delete, which is the one write that cannot be retried from here', async () => {
    sessionPermissions.push('staff:delete');
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'delete_staff_scoped') return Promise.reject(new Error('boom'));
      return defaultInvokeTable(cmd);
    });

    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    fireEvent.click(screen.getByTestId('staff-edit-staff-2'));
    fireEvent.click(await screen.findByTestId('staff-delete-staff-2'));
    fireEvent.click(within(await screen.findByRole('dialog')).getByTestId('confirm-dialog-confirm'));

    await waitFor(() => {
      expect(document.querySelector('.toast--error')?.textContent).toContain('Could not delete staff member');
    }, FAST_WAIT);
  });

  it('confirms a successful create by name', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    fireEvent.click(screen.getByRole('button', { name: /add staff/i }));
    const dialog = screen.getByRole('dialog');
    fireEvent.change(within(dialog).getByRole('textbox', { name: /username/i }), { target: { value: 'newuser' } });
    fireEvent.change(within(dialog).getByRole('textbox', { name: /display name/i }), { target: { value: 'New User' } });
    fireEvent.change(within(dialog).getByPlaceholderText(/enter pin/i), { target: { value: '1234' } });
    fireEvent.change(within(dialog).getByRole('combobox', { name: /^role/i }), { target: { value: 'role-staff' } });
    await fillRequiredProfile(dialog);
    fireEvent.click(within(dialog).getByRole('button', { name: /create/i }));

    await waitFor(() => {
      expect(document.querySelector('.toast--success')?.textContent).toContain('New User created successfully');
    }, FAST_WAIT);
  });

  it('does not carry a withheld identity into the next create form', async () => {
    // The withheld flag is reset by the drawer's open reset, not by the
    // profile read (a create form reads no profile at all). Without the
    // reset, editing a member whose identity was withheld and then pressing
    // Add Staff leaves the NEW form's identity fields disabled and labelled
    // "hidden" — a create form that cannot be completed.
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'get_staff_profile_scoped') {
        return Promise.resolve({ ...SAMPLE_PROFILE, national_id: null, tax_id: null, identity_withheld: true });
      }
      return defaultInvokeTable(cmd);
    });

    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    fireEvent.click(screen.getByTestId('staff-edit-staff-1'));
    const editDialog = await screen.findByRole('dialog');
    await waitFor(() => {
      expect(within(editDialog).getByLabelText('National ID (hidden)')).toBeDisabled();
    }, FAST_WAIT);

    fireEvent.click(within(editDialog).getByTestId('staff-detail-cancel'));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument(), FAST_WAIT);

    fireEvent.click(screen.getByRole('button', { name: /add staff/i }));
    const createDialog = screen.getByRole('dialog');

    expect(within(createDialog).queryByLabelText('National ID (hidden)')).not.toBeInTheDocument();
    const nationalId = within(createDialog).getByLabelText('National ID *');
    expect(nationalId).toBeEnabled();
    expect(within(createDialog).getByLabelText('National ID Type *')).toBeEnabled();
  });

  it('renders the global-tier status footer with health pulse, refresh action, and version', async () => {
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    expect(screen.getByTestId('staff-mgmt-footer')).toBeInTheDocument();
    expect(screen.getByTestId('staff-footer-sync')).toHaveTextContent('Connected');
    expect(screen.getByTestId('staff-footer-location')).toHaveTextContent('Main Store');
    expect(screen.getByTestId('staff-footer-location').querySelector('svg path')).toHaveAttribute(
      'd',
      'M21 10c0 7-9 13-9 13s-9-6-9-13a9 9 0 0 1 18 0z'
    );
    expect(screen.getByTestId('staff-footer-refresh-btn')).toBeInTheDocument();
    // Live version + build stamp, not the hardcoded 'v0.0.41' this asserted
    // before 2026-10-04. The stamp is what distinguishes one build from
    // another within a single release. Outside Tauri getVersion() rejects,
    // so the probe's 0.0.0 sentinel is omitted and only the stamp renders;
    // a build that answers prints 'v<version> · <stamp>'.
    const versionEl = screen.getByTestId('staff-footer-version');
    expect(versionEl).toHaveTextContent(
      /^(v\d+\.\d+\.\d+ · )?[0-9a-f]{7}(\+dirty)?$/,
    );
    expect(versionEl).not.toHaveTextContent('v0.0.0');

    fireEvent.click(screen.getByTestId('staff-footer-refresh-btn'));
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('list_staff_scoped', expect.anything());
    });
  });

// ── Replay guards, lapsed sessions and the Pro CTA (round 141) ───

describe('StaffManagementScreen — replay guards and lapsed sessions (round 141)', () => {
  function holdUpdateStaff() {
    const box: { resolve: ((value: unknown) => void) | null } = { resolve: null };
    const gate = new Promise((resolve) => {
      box.resolve = resolve;
    });
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'update_staff_scoped') return gate;
      return defaultInvokeTable(cmd);
    });
    return box;
  }

  it('writes the deactivation once when Confirm is dispatched twice in one tick', async () => {
    const box = holdUpdateStaff();
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    fireEvent.click(screen.getByTestId('staff-edit-staff-1'));
    fireEvent.click(await screen.findByTestId('staff-toggle-active-staff-1'));

    const dialog = await screen.findByRole('dialog');
    // Both clicks land before React commits `loading`, so both reach the handler;
    // the ref is the only thing standing between the account and two writes.
    act(() => {
      fireEvent.click(within(dialog).getByTestId('confirm-dialog-confirm'));
      fireEvent.click(within(dialog).getByTestId('confirm-dialog-confirm'));
    });

    await waitFor(() => {
      const writes = invokeMock.mock.calls.filter(
        (call: unknown[]) => call[0] === 'update_staff_scoped',
      );
      expect(writes).toHaveLength(1);
    }, FAST_WAIT);
    await act(async () => {
      box.resolve?.(null);
    });
  });

  it('keeps the confirmation open when Escape lands mid-write', async () => {
    const box = holdUpdateStaff();
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    fireEvent.click(screen.getByTestId('staff-edit-staff-1'));
    fireEvent.click(await screen.findByTestId('staff-toggle-active-staff-1'));
    const dialog = await screen.findByRole('dialog');
    fireEvent.click(within(dialog).getByTestId('confirm-dialog-confirm'));

    await act(async () => {
      fireEvent.keyDown(document, { key: 'Escape' });
    });
    // cancelDeactivate refuses while the write is in flight: dismissing the
    // dialog here would strand the operator with no spinner and no answer.
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    await act(async () => {
      box.resolve?.(null);
    });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument(), FAST_WAIT);
  });

  it('sells Premium from the approaching-limit banner', async () => {
    vi.mocked(useSubscription).mockReturnValue({
      caps: makeSubscriptionCaps({ tier: 'pro', maxStaffUsers: 20, staffCount: 16 }),
      state: 'active',
      loading: false,
      refresh: vi.fn(),
    });
    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    const openSpy = vi.spyOn(window, 'open').mockImplementation(() => null);
    try {
      fireEvent.click(screen.getByTestId('staff-quota-upgrade-btn'));
      // The banner copy names the cap; the DESTINATION is the only place the
      // target tier is stated, and a wrong anchor lands on an unbuyable card.
      expect(openSpy).toHaveBeenCalledWith(
        expect.stringContaining('/pricing/#premium'),
        '_blank',
        expect.any(String),
      );
    } finally {
      openSpy.mockRestore();
    }
  });
});
});


// ── The exit ladder, the mid-write Escapes and the refusal tails (round 118) ──
//
// Dark because the suite's shapes never produced them: the back control was clicked
// ONCE and only at the default motion setting; no case pressed Escape while a write was
// in flight (the Cancel button is disabled then, but the Modal's own onClose is not); and
// no delete was ever REFUSED.
describe('StaffManagementScreen exit, mid-write Escape and refusal (round 118)', () => {
  it('navigates once when Back is pressed twice during the exit', async () => {
    window.location.hash = '#/staff';
    const { container } = renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    setActiveWorkspaceMock.mockClear();

    const backBtn = screen.getByTestId('staff-back-btn');
    fireEvent.click(backBtn);
    expect(container.querySelector('.staff-mgmt')).toHaveClass('staff-mgmt--exiting');
    // The second press lands inside the exit window: the guard returns BEFORE any
    // second navigation is scheduled, so the picker is entered exactly once.
    fireEvent.click(backBtn);

    await waitFor(() => expect(window.location.hash).toBe(''), FAST_WAIT);
    await waitFor(() => expect(setActiveWorkspaceMock).toHaveBeenCalledTimes(1), FAST_WAIT);
  });

  it('leaves immediately when reduced motion asks for no exit animation', async () => {
    window.location.hash = '#/staff';
    animBox.zero = true;
    try {
      renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
      await waitForTable();
      setActiveWorkspaceMock.mockClear();

      fireEvent.click(screen.getByTestId('staff-back-btn'));

      // delay === 0: no timer at all, the picker is entered in the same tick.
      expect(setActiveWorkspaceMock).toHaveBeenCalledTimes(1);
      expect(window.location.hash).toBe('');
    } finally {
      animBox.zero = false;
    }
  });

  it('keeps the deactivate dialog when Escape arrives mid-write, then closes on settle', async () => {
    let releaseUpdate: (() => void) | undefined;
    invokeMock.mockImplementation(((cmd: string) => {
      if (cmd === 'update_staff_scoped') {
        return new Promise((resolve) => { releaseUpdate = () => resolve(SAMPLE_STAFF[0]); });
      }
      return defaultInvokeTable(cmd);
    }) as never);

    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    fireEvent.click(screen.getByTestId('staff-edit-staff-1'));
    await screen.findByRole('dialog');
    fireEvent.click(await screen.findByTestId('staff-toggle-active-staff-1'));
    fireEvent.click(within(await screen.findByRole('dialog')).getByTestId('confirm-dialog-confirm'));

    // The write is in flight and the dialog's Cancel is disabled; the Modal's own
    // Escape path still calls onCancel, which must refuse.
    // Modal closes through its exit fade, so the cancel callback lands ~300ms later --
    // AFTER the assertion window. Waiting past the fade is what puts cancelDeactivate
    // in front of a still-pending write, and the guard is what keeps the dialog up.
    // The click starts the fade; the cancel callback lands after the mirror animation, so
    // the wait must be its OWN act. Measured: firing and waiting inside one act leaves the
    // timer's setState uncommitted and the guard never runs.
    await act(async () => {
      const overlays = document.querySelectorAll('.modal-overlay');
      fireEvent.click(overlays[overlays.length - 1]!);
    });
    await act(async () => { await new Promise((resolve) => setTimeout(resolve, 500)); });
    expect(screen.queryByTestId('confirm-dialog-confirm')).not.toBeNull();

    releaseUpdate?.();
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument(), FAST_WAIT);
  });

  it('keeps the delete dialog when Escape arrives mid-write, then closes on settle', async () => {
    sessionPermissions.push('staff:delete');
    let releaseDelete: (() => void) | undefined;
    invokeMock.mockImplementation(((cmd: string) => {
      if (cmd === 'delete_staff_scoped') {
        return new Promise((resolve) => { releaseDelete = () => resolve(null); });
      }
      return defaultInvokeTable(cmd);
    }) as never);
    try {
      renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
      await waitForTable();
      fireEvent.click(screen.getByTestId('staff-edit-staff-2'));
      await screen.findByRole('dialog');
      fireEvent.click(await screen.findByTestId('staff-delete-staff-2'));
      fireEvent.click(within(await screen.findByRole('dialog')).getByTestId('confirm-dialog-confirm'));

      await act(async () => {
        const overlays = document.querySelectorAll('.modal-overlay');
        fireEvent.click(overlays[overlays.length - 1]!);
      });
      await act(async () => { await new Promise((resolve) => setTimeout(resolve, 500)); });
      expect(screen.queryByTestId('confirm-dialog-confirm')).not.toBeNull();

      releaseDelete?.();
      await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument(), FAST_WAIT);
    } finally {
      sessionPermissions.pop();
    }
  });

  it('reports a refused delete and leaves the member on the roster', async () => {
    sessionPermissions.push('staff:delete');
    invokeMock.mockImplementation(((cmd: string) => {
      if (cmd === 'delete_staff_scoped') return Promise.reject(new Error('db is locked'));
      return defaultInvokeTable(cmd);
    }) as never);
    try {
      renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
      await waitForTable();
      fireEvent.click(screen.getByTestId('staff-edit-staff-2'));
      await screen.findByRole('dialog');
      fireEvent.click(await screen.findByTestId('staff-delete-staff-2'));
      fireEvent.click(within(await screen.findByRole('dialog')).getByTestId('confirm-dialog-confirm'));

      await waitFor(() => expect(screen.getByText('Could not delete staff member')).toBeInTheDocument(), FAST_WAIT);
      expect(screen.queryByText(/db is locked/)).toBeNull();
      // The row is still listed: a refused trash write is not a trashed member.
      await waitFor(() => expect(screen.getByTestId('staff-edit-staff-2')).toBeInTheDocument(), FAST_WAIT);
    } finally {
      sessionPermissions.pop();
    }
  });

  it('suppresses the browser context menu on the screen root', async () => {
    const { container } = renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();

    const root = container.querySelector('.staff-mgmt')!;
    // fireEvent returns false when a listener called preventDefault.
    expect(fireEvent.contextMenu(root)).toBe(false);
  });

  it('reports a refused impersonation and stays on the roster', async () => {
    invokeMock.mockImplementation(((cmd: string) => {
      if (cmd === 'impersonate_user_scoped') return Promise.reject(new Error('operator seat unavailable'));
      return defaultInvokeTable(cmd);
    }) as never);

    renderWithProvidersSync(<ImpersonationProvider><StaffManagementScreen /></ImpersonationProvider>, staffFtl);
    await waitForTable();
    fireEvent.click(screen.getByTestId('staff-edit-staff-1'));
    await screen.findByRole('dialog');
    fireEvent.click(await screen.findByTestId('staff-impersonate-staff-1'));

    // The refusal is reported by localized copy (ERR-05 keeps the backend text out) and
    // the operator is not impersonated: the roster stays, no session swap happened.
    await waitFor(() => expect(screen.getByText('Could not start impersonation')).toBeInTheDocument(), FAST_WAIT);
    expect(screen.queryByText(/operator seat unavailable/)).toBeNull();
  });
});
