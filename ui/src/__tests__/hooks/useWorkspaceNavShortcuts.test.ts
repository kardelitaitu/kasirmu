import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { renderHook } from '@testing-library/react';
import { useWorkspaceNavShortcuts } from '@/app/workspace-nav-shortcuts';

describe('useWorkspaceNavShortcuts', () => {
  beforeEach(() => {
    document.body.innerHTML = '';
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('calls onBack when Escape is pressed and no modal is open', () => {
    const onBack = vi.fn();
    renderHook(() => useWorkspaceNavShortcuts('admin', onBack));

    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));

    expect(onBack).toHaveBeenCalledTimes(1);
  });

  it('does NOT call onBack when Escape is pressed and a modal is open', () => {
    const onBack = vi.fn();
    const modal = document.createElement('div');
    modal.setAttribute('aria-modal', 'true');
    document.body.appendChild(modal);

    renderHook(() => useWorkspaceNavShortcuts('admin', onBack));

    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));

    expect(onBack).not.toHaveBeenCalled();
  });

  it('calls onBack when Ctrl+Shift+Escape is pressed even with a modal open', () => {
    const onBack = vi.fn();
    const modal = document.createElement('div');
    modal.setAttribute('aria-modal', 'true');
    document.body.appendChild(modal);

    renderHook(() => useWorkspaceNavShortcuts('admin', onBack));

    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Escape', ctrlKey: true, shiftKey: true, bubbles: true }),
    );

    expect(onBack).toHaveBeenCalledTimes(1);
  });

  it('does NOT call onBack on non-Escape keys', () => {
    const onBack = vi.fn();
    renderHook(() => useWorkspaceNavShortcuts('admin', onBack));

    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'F11', bubbles: true }));
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'a', bubbles: true }));

    expect(onBack).not.toHaveBeenCalled();
  });

  it('does not register any listener when active is null', () => {
    const onBack = vi.fn();
    renderHook(() => useWorkspaceNavShortcuts(null, onBack));

    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));

    expect(onBack).not.toHaveBeenCalled();
  });

  it.each(['store-pos', 'restaurant-pos'])(
    'reserves plain Escape in %s so the POS screen unwinds its own layers',
    (workspace) => {
      const onBack = vi.fn();
      renderHook(() => useWorkspaceNavShortcuts(workspace, onBack));

      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));

      expect(onBack).not.toHaveBeenCalled();
    },
  );

  it.each(['store-pos', 'restaurant-pos'])(
    'still honours Ctrl+Shift+Escape as the emergency escape in %s',
    (workspace) => {
      const onBack = vi.fn();
      renderHook(() => useWorkspaceNavShortcuts(workspace, onBack));

      document.dispatchEvent(
        new KeyboardEvent('keydown', { key: 'Escape', ctrlKey: true, shiftKey: true, bubbles: true }),
      );

      expect(onBack).toHaveBeenCalledTimes(1);
    },
  );

  it('removes the keydown listener on unmount', () => {
    const onBack = vi.fn();
    const { unmount } = renderHook(() => useWorkspaceNavShortcuts('admin', onBack));

    unmount();

    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));

    expect(onBack).not.toHaveBeenCalled();
  });
});
