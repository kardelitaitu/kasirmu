import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { withFluent } from '@/i18n/test-utils';
import settingsFtl from '@/locales/settings.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import WorkspaceSettingsModal from '@/features/settings/WorkspaceSettingsModal';
import {
  enterNestedModal,
  exitNestedModal,
  getNestedDepth,
} from '@/features/settings/nestedModalDepth';

// ── The arms the component's own suite cannot reach ──────────────────────
//
// The sibling suite replaces the focus-trap hook with a bare vi.fn(), so the
// onEscape arrow it is handed never runs, and it never touches the nested-depth
// tracker, so the depth subscription and the trap suspension are inert there.
// This file keeps the REAL trap, the REAL depth tracker and the real exit
// animation, and only stubs the cards.
//
// NOT COVERED, and proved dead rather than skipped: the useWorkspaceOptional
// catch (useWorkspace throwing with no provider) cannot be the thing that saves
// the render. The modal mounts its own SettingsProvider, and that provider calls
// useWorkspace itself - so with no provider the child throws first and the tree
// dies regardless of the fallback. Measured: with the workspace module left real
// and no provider, all four cases failed inside SettingsContext.tsx:280, not
// inside the modal.
//
// Nested depth is module state, so it is drained after every case.

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({
    activeWorkspace: 'store-pos',
    setActiveWorkspace: vi.fn(),
    availableWorkspaces: [],
    workspaceScreens: [],
    loading: false,
  }),
}));

const authBox = vi.hoisted(() => ({ role: 'manager', isManager: true, session: true }));

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({
    session: authBox.session
      ? {
          user_id: 'user-1',
          username: 'manager',
          role_name: authBox.role,
          token: 'tok-1',
          role_id: 'role-1',
          display_name: 'Manager',
        }
      : null,
    loading: false,
    error: null,
    login: vi.fn(),
    logout: vi.fn(),
    clearError: vi.fn(),
    isManager: authBox.isManager,
    isOwner: false,
  }),
}));

const Card = ({ name }: { name: string }) => <div data-testid="card">{name}</div>;

vi.mock('@/features/settings/workspace-cards', () => ({
  WorkspaceStorePosSettings: () => <Card name="store" />,
  WorkspaceRestaurantPosSettings: () => <Card name="restaurant" />,
  WorkspaceKdsSettings: () => <Card name="kds" />,
  WorkspaceInventorySettings: () => <Card name="inventory" />,
  TerminalPreferencesCard: () => <Card name="terminal" />,
}));

function mount() {
  const onClose = vi.fn();
  const view = render(
    withFluent(
      <WorkspaceSettingsModal open onClose={onClose} workspaceType="store-pos" terminalId="t-1" />,
      settingsFtl,
      sharedFtl,
    ),
  );
  return { ...view, onClose };
}

function backdrop(): HTMLElement {
  const el = Array.from(document.body.children).find(
    (node) => node instanceof HTMLElement && node.getAttribute('role') === 'presentation',
  );
  if (!(el instanceof HTMLElement)) throw new Error('backdrop not found');
  return el;
}

afterEach(() => {
  while (getNestedDepth() > 0) exitNestedModal();
  authBox.role = 'manager';
  authBox.isManager = true;
  authBox.session = true;
});

describe('WorkspaceSettingsModal - trap Escape, backdrop and nested depth', () => {
  it('closes through the focus trap on Escape', async () => {
    const { onClose } = mount();
    fireEvent.keyDown(document, { key: 'Escape' });
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
    expect(screen.getByTestId('card')).toBeTruthy();
  });

  it('closes when the backdrop itself is pressed', async () => {
    const { onClose } = mount();
    fireEvent.click(backdrop());
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  });

  it('ignores a press that lands on the panel, not the backdrop', async () => {
    const { onClose } = mount();
    fireEvent.click(screen.getByRole('dialog'));
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(onClose).not.toHaveBeenCalled();
  });

  it('badges an auditor as auditor rather than staff', () => {
    authBox.role = 'auditor';
    authBox.isManager = false;
    mount();
    expect(document.body.textContent).toContain('Auditor');
  });

  it('falls back to the staff badge when there is no session at all', () => {
    authBox.session = false;
    authBox.isManager = false;
    mount();
    // session is null, so the role read must not throw and the badge lands on
    // the staff copy.
    expect(document.body.textContent).toContain('Staff');
  });

  it('suspends the trap while a nested modal is open, then restores it', async () => {
    const { onClose } = mount();

    act(() => {
      enterNestedModal();
    });
    fireEvent.keyDown(document, { key: 'Escape' });
    // The depth subscription flipped the trap off: an Escape meant for the inner
    // dialog must not also dismiss the outer one.
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(onClose).not.toHaveBeenCalled();

    act(() => {
      exitNestedModal();
    });
    fireEvent.keyDown(document, { key: 'Escape' });
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  });
});
