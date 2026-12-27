//! StaffTrashPanel — the Trash tab's own suite (round 134).
//!
//! The panel had NO test of its own: StaffManagementScreen.test.tsx mounts the
//! tab and asserts a double tap sends one restore, so the retention count, the
//! no-session load, both restore latches and their failure arms never ran.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { renderWithFluentSync } from '@/__tests__/test-utils/render';
import { ToastProvider } from '@/components/Toast';
import staffFtl from '@/locales/staff.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

const tokenStore = vi.hoisted(() => {
  let token: string | null = 'tok-1';
  const listeners = new Set<() => void>();
  return {
    get: () => token,
    set: (v: string | null) => { token = v; listeners.forEach((l) => l()); },
    subscribe: (l: () => void) => { listeners.add(l); return () => { listeners.delete(l); }; },
    reset: () => { token = 'tok-1'; },
  };
});

const staffTrashApiMocks = vi.hoisted(() => ({
  staffTrash: vi.fn(),
  roleTrash: vi.fn(),
  restoreStaff: vi.fn(),
  restoreRole: vi.fn(),
}));

vi.mock('@/contexts/WorkspaceContext', async () => {
  const { useSyncExternalStore: use } = await import('react');
  return {
    useWorkspace: () => ({ sessionToken: use(tokenStore.subscribe, tokenStore.get) }),
  };
});

vi.mock('@/api/staff', () => ({
  listStaffTrashScoped: staffTrashApiMocks.staffTrash,
  listRoleTrashScoped: staffTrashApiMocks.roleTrash,
  restoreStaffScoped: staffTrashApiMocks.restoreStaff,
  restoreRoleScoped: staffTrashApiMocks.restoreRole,
}));

import { StaffTrashPanel } from '@/features/staff/components/StaffTrashPanel';

const daysAgo = (n: number) => new Date(Date.now() - n * 86_400_000).toISOString();

function member(over: Record<string, unknown>) {
  return {
    id: 'u-1', username: 'jane', display_name: 'Jane', role_id: 'role-1', role_name: 'Manager',
    is_active: false, created_at: daysAgo(30), deleted_at: daysAgo(3),
    ...over,
  };
}

function role(over: Record<string, unknown>) {
  return { id: 'role-9', name: 'Barista', description: 'Makes coffee', deleted_at: daysAgo(10), ...over };
}

function mount(canManageRoles = true, onRestored = vi.fn()) {
  const view = renderWithFluentSync(
    <ToastProvider>
      <StaffTrashPanel canManageRoles={canManageRoles} onRestored={onRestored} />
    </ToastProvider>,
    staffFtl,
    sharedFtl,
  );
  return { view, onRestored };
}

const toastText = () => document.querySelector('.toast__message')?.textContent ?? '';

beforeEach(() => {
  tokenStore.reset();
  staffTrashApiMocks.staffTrash.mockReset();
  staffTrashApiMocks.roleTrash.mockReset();
  staffTrashApiMocks.restoreStaff.mockReset();
  staffTrashApiMocks.restoreRole.mockReset();
  staffTrashApiMocks.staffTrash.mockResolvedValue([member({})]);
  staffTrashApiMocks.roleTrash.mockResolvedValue([role({})]);
  staffTrashApiMocks.restoreStaff.mockResolvedValue(null);
  staffTrashApiMocks.restoreRole.mockResolvedValue(null);
});

describe('StaffTrashPanel', () => {
  it('counts the retention window per row and floors a missing or unparsable stamp at zero', async () => {
    staffTrashApiMocks.staffTrash.mockResolvedValue([
      member({ id: 'u-1', display_name: 'Jane', deleted_at: daysAgo(3) }),
      member({ id: 'u-2', display_name: 'NoStamp', deleted_at: null }),
    ]);
    staffTrashApiMocks.roleTrash.mockResolvedValue([role({ id: 'role-9', deleted_at: 'not-a-date' })]);
    mount();

    await waitFor(() => expect(screen.getByText('Jane')).toBeInTheDocument());
    expect(screen.getByText('NoStamp')).toBeInTheDocument();
    expect(screen.getByText('Barista')).toBeInTheDocument();
    expect(document.body.textContent).toMatch(/87 days/);
    expect(document.body.textContent).toMatch(/0 days/);
  });

  it('renders the staff half only, and reads no roles, without the role grant', async () => {
    mount(false);
    await waitFor(() => expect(screen.getByText('Jane')).toBeInTheDocument());
    expect(staffTrashApiMocks.roleTrash).not.toHaveBeenCalled();
    expect(screen.queryByText('Barista')).toBeNull();
  });

  it('never reads the trash without a session and never claims an empty one', async () => {
    tokenStore.set(null);
    mount();
    expect(document.querySelector('.staff-mgmt-trash-loading')).toBeTruthy();
    expect(staffTrashApiMocks.staffTrash).not.toHaveBeenCalled();
    expect(staffTrashApiMocks.roleTrash).not.toHaveBeenCalled();
    expect(document.querySelector('[data-testid="staff-trash-empty"]')).toBeNull();
  });

  it('restores a member, reloads both lists and reports the name', async () => {
    const { onRestored } = mount();
    await waitFor(() => expect(screen.getByText('Jane')).toBeInTheDocument());

    fireEvent.click(screen.getByTestId('staff-trash-restore-u-1'));
    await waitFor(() => expect(toastText()).toContain('Jane restored'));
    expect(staffTrashApiMocks.restoreStaff).toHaveBeenCalledWith('tok-1', 'u-1');
    expect(onRestored).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(staffTrashApiMocks.staffTrash).toHaveBeenCalledTimes(2));
  });

  it('restores a member once for a double tap', async () => {
    mount();
    await waitFor(() => expect(screen.getByText('Jane')).toBeInTheDocument());

    const button = screen.getByTestId('staff-trash-restore-u-1');
    act(() => {
      fireEvent.click(button);
      fireEvent.click(button);
    });
    await waitFor(() => expect(staffTrashApiMocks.restoreStaff).toHaveBeenCalledTimes(1));
  });

  it('claims the empty state only when neither half has a row', async () => {
    staffTrashApiMocks.staffTrash.mockResolvedValue([]);
    staffTrashApiMocks.roleTrash.mockResolvedValue([]);
    mount();
    await waitFor(() => expect(screen.getByTestId('staff-trash-empty')).toBeInTheDocument());
    expect(screen.getByText('Nothing in the trash')).toBeInTheDocument();
  });

  it('reports a refused member restore and leaves the live lists alone', async () => {
    staffTrashApiMocks.restoreStaff.mockRejectedValueOnce(new Error('db is locked'));
    const { onRestored } = mount();
    await waitFor(() => expect(screen.getByText('Jane')).toBeInTheDocument());

    fireEvent.click(screen.getByTestId('staff-trash-restore-u-1'));
    await waitFor(() => expect(toastText()).toContain('Could not restore. Try again.'));
    expect(document.body.textContent).not.toContain('db is locked');
    expect(onRestored).not.toHaveBeenCalled();
    expect(staffTrashApiMocks.staffTrash).toHaveBeenCalledTimes(1);
  });

  it('releases the member latch when the session lapses, so a later tap still restores', async () => {
    mount();
    await waitFor(() => expect(screen.getByText('Jane')).toBeInTheDocument());

    act(() => tokenStore.set(null));
    fireEvent.click(screen.getByTestId('staff-trash-restore-u-1'));
    expect(staffTrashApiMocks.restoreStaff).not.toHaveBeenCalled();

    act(() => tokenStore.set('tok-2'));
    // A new token re-runs the read, so the list is briefly a skeleton again.
    await waitFor(() => expect(screen.getByTestId('staff-trash-restore-u-1')).toBeInTheDocument());
    fireEvent.click(screen.getByTestId('staff-trash-restore-u-1'));
    await waitFor(() => expect(staffTrashApiMocks.restoreStaff).toHaveBeenCalledWith('tok-2', 'u-1'));
  });

  it('restores a role once for a double tap and reports the role name', async () => {
    const { onRestored } = mount();
    await waitFor(() => expect(screen.getByText('Barista')).toBeInTheDocument());

    const button = screen.getByTestId('staff-trash-restore-role-9');
    act(() => {
      fireEvent.click(button);
      fireEvent.click(button);
    });
    await waitFor(() => expect(toastText()).toContain('Restored the Barista role.'));
    expect(staffTrashApiMocks.restoreRole).toHaveBeenCalledTimes(1);
    expect(staffTrashApiMocks.restoreRole).toHaveBeenCalledWith('tok-1', 'role-9');
    expect(onRestored).toHaveBeenCalledTimes(1);
  });

  it('releases the role latch when the session lapses, so a later tap still restores', async () => {
    mount();
    await waitFor(() => expect(screen.getByText('Barista')).toBeInTheDocument());

    act(() => tokenStore.set(null));
    fireEvent.click(screen.getByTestId('staff-trash-restore-role-9'));
    expect(staffTrashApiMocks.restoreRole).not.toHaveBeenCalled();

    act(() => tokenStore.set('tok-2'));
    await waitFor(() => expect(screen.getByTestId('staff-trash-restore-role-9')).toBeInTheDocument());
    fireEvent.click(screen.getByTestId('staff-trash-restore-role-9'));
    await waitFor(() => expect(staffTrashApiMocks.restoreRole).toHaveBeenCalledWith('tok-2', 'role-9'));
  });

  it('reports a refused role restore', async () => {
    staffTrashApiMocks.restoreRole.mockRejectedValueOnce(new Error('nope'));
    mount();
    await waitFor(() => expect(screen.getByText('Barista')).toBeInTheDocument());

    fireEvent.click(screen.getByTestId('staff-trash-restore-role-9'));
    await waitFor(() => expect(toastText()).toContain('Could not restore. Try again.'));
  });

  it('reports a refused load and retries it', async () => {
    staffTrashApiMocks.staffTrash.mockRejectedValueOnce(new Error('offline')).mockResolvedValueOnce([member({})]);
    mount();
    await waitFor(() => expect(document.querySelector('.staff-mgmt-load-error')).toBeTruthy());
    expect(document.querySelector('.staff-mgmt-load-error-message')?.textContent).toBe('Could not load the trash');

    fireEvent.click(screen.getByTestId('staff-trash-retry-btn'));
    await waitFor(() => expect(screen.getByText('Jane')).toBeInTheDocument());
    expect(staffTrashApiMocks.staffTrash).toHaveBeenCalledTimes(2);
  });
});