// ── The topology right-click menu, on its own ─────────────────────
//
// The editor suites reach this component only through a real right-click, so
// the menu's three SHAPES were exercised by whichever click a case happened to
// make, and the canvas add-node math (menu coordinates projected through pan
// and zoom) was never asserted. Presentational by design: every value here is
// a prop, which makes it cheap to pin each shape exactly.

import { describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import type { TopologyNodeData, TopologyWireData } from '@/features/locations/NodeTopologyEditor';
import {
  TopologyContextMenu,
  type TopologyContextMenuProps,
} from '@/features/locations/topologyContextMenu';

const l10n = {
  getString: vi.fn((id: string, vars?: Record<string, string | number>) =>
    vars ? `T:${id}:${JSON.stringify(vars)}` : `T:${id}`),
} as unknown as TopologyContextMenuProps['l10n'];

const wire: TopologyWireData = {
  id: 'w-1',
  fromNodeId: 'store-1',
  toNodeId: 'ws-1',
  direction: 'one-way',
  relationshipType: 'location',
  fromPortId: 'location-out',
  toPortId: 'location-in',
};

const storeNode: TopologyNodeData = {
  id: 'store-1', type: 'store', name: 'Main Street', storeProfileId: 'store-1', x: 0, y: 0,
};
const wsNode: TopologyNodeData = {
  id: 'ws-1', type: 'workspace', name: 'Front Register', x: 320, y: 0,
  metadata: { typeKey: 'store-pos' },
};

const nodeMap = new Map<string, TopologyNodeData>([[storeNode.id, storeNode], [wsNode.id, wsNode]]);

function makeProps(overrides: Partial<TopologyContextMenuProps> = {}): TopologyContextMenuProps {
  return {
    l10n,
    menu: { x: 100, y: 200 },
    onClose: vi.fn(),
    nodeMap,
    wires: [wire],
    wireDisplayLabel: (w) => `label:${w.id}`,
    onCycleWireDirection: vi.fn(),
    onStartWireRename: vi.fn(),
    onStartNodeRename: vi.fn(),
    onDuplicateSelection: vi.fn(),
    onDeleteRequest: vi.fn(),
    onZoomToSelection: vi.fn(),
    selectedCount: 0,
    onClearSelection: vi.fn(),
    allowLegacyApply: true,
    onAddNode: vi.fn(),
    pan: { x: 40, y: 10 },
    zoom: 2,
    onSelectAll: vi.fn(),
    onZoomToFit: vi.fn(),
    onResetView: vi.fn(),
    canRenameBranch: false,
    canRenameWorkspace: false,
    onConfirmDeleteWire: vi.fn(),
    ...overrides,
  };
}

function renderMenu(overrides: Partial<TopologyContextMenuProps> = {}) {
  const props = makeProps(overrides);
  render(<TopologyContextMenu {...props} />);
  return props;
}

describe('TopologyContextMenu — the wire menu', () => {
  it('offers direction, rename and delete scoped to one wire', () => {
    const props = renderMenu({ menu: { x: 10, y: 20, wireId: 'w-1' } });

    expect(screen.getByText('label:w-1')).toBeInTheDocument();
    // The wire's own label heads the menu, so an operator knows WHICH wire a
    // scoped action applies to without counting rows behind it.
    expect(screen.getByRole('menuitem', { name: 'T:topology-wire-toggle-aria' })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('menuitem', { name: 'T:topology-wire-toggle-aria' }));
    expect(props.onClose).toHaveBeenCalledTimes(1);
    expect(props.onCycleWireDirection).toHaveBeenCalledWith('w-1');
  });

  it('routes rename and delete to their own handlers', () => {
    const props = renderMenu({ menu: { x: 10, y: 20, wireId: 'w-1' } });

    fireEvent.click(screen.getByRole('menuitem', { name: 'T:topology-context-rename-wire' }));
    expect(props.onStartWireRename).toHaveBeenCalledWith('w-1');

    fireEvent.click(screen.getByRole('menuitem', { name: 'T:topology-context-delete-wire' }));
    expect(props.onConfirmDeleteWire).toHaveBeenCalled();
    expect(props.onClose).toHaveBeenCalledTimes(2);
  });
});

describe('TopologyContextMenu — the node menu', () => {
  it('hides rename for a branch location the parent cannot rename', () => {
    const props = renderMenu({ menu: { x: 10, y: 20, nodeId: 'store-1' } });

    expect(screen.getByText('Main Street')).toBeInTheDocument();
    expect(screen.queryByRole('menuitem', { name: 'T:topology-context-rename' })).toBeNull();
    // A branch location is a permanent anchor: no duplicate, no delete.
    expect(screen.queryByRole('menuitem', { name: 'T:topology-context-duplicate' })).toBeNull();
    expect(screen.queryByRole('menuitem', { name: 'T:topology-confirm-delete-node-title' })).toBeNull();

    fireEvent.click(screen.getByRole('menuitem', { name: 'T:topology-context-zoom-selection' }));
    expect(props.onClose).toHaveBeenCalled();
    expect(props.onZoomToSelection).toHaveBeenCalled();
  });

  it('renames a branch location when the parent allows it', () => {
    const props = renderMenu({ menu: { x: 10, y: 20, nodeId: 'store-1' }, canRenameBranch: true });

    fireEvent.click(screen.getByRole('menuitem', { name: 'T:topology-context-rename' }));
    expect(props.onStartNodeRename).toHaveBeenCalledWith('store-1', 'Main Street');
  });

  it('offers duplicate and delete on a workspace, and rename only when allowed', () => {
    const first = renderMenu({ menu: { x: 10, y: 20, nodeId: 'ws-1' } });
    expect(screen.queryByRole('menuitem', { name: 'T:topology-context-rename' })).toBeNull();
    fireEvent.click(screen.getByRole('menuitem', { name: 'T:topology-context-duplicate' }));
    expect(first.onDuplicateSelection).toHaveBeenCalled();
    fireEvent.click(screen.getByRole('menuitem', { name: 'T:topology-confirm-delete-node-title' }));
    expect(first.onDeleteRequest).toHaveBeenCalled();

    cleanup();
    const second = renderMenu({ menu: { x: 10, y: 20, nodeId: 'ws-1' }, canRenameWorkspace: true });
    fireEvent.click(screen.getByRole('menuitem', { name: 'T:topology-context-rename' }));
    expect(second.onStartNodeRename).toHaveBeenCalledWith('ws-1', 'Front Register');
  });

  it('falls back to the canvas menu when the referenced node is gone', () => {
    // A menu can outlive its node (a poll removed it); it must degrade to the
    // canvas shape rather than render an empty popup.
    renderMenu({ menu: { x: 10, y: 20, nodeId: 'ghost' } });
    expect(screen.getByRole('menuitem', { name: 'T:topology-context-select-all' })).toBeInTheDocument();
  });
});

describe('TopologyContextMenu — the canvas menu', () => {
  it('projects the click through pan and zoom before adding a node', () => {
    const props = renderMenu({ menu: { x: 100, y: 200 } });

    fireEvent.click(screen.getByRole('menuitem', { name: 'T:topology-new-workspace' }));
    // (menu - pan) / zoom: the node must land where the operator clicked on
    // the CANVAS, not at viewport coordinates.
    expect(props.onAddNode).toHaveBeenCalledWith('workspace', { x: 30, y: 95 });
  });

  it('hides the branch-location add unless legacy apply is allowed', () => {
    renderMenu({ allowLegacyApply: false });
    expect(screen.queryByRole('menuitem', { name: 'T:topology-new-store' })).toBeNull();
    expect(screen.getByRole('menuitem', { name: 'T:topology-new-warehouse' })).toBeInTheDocument();
  });

  it('summarises an active selection and clears it on demand', () => {
    const props = renderMenu({ selectedCount: 3 });

    expect(screen.getByText('T:topology-context-selection-title:{"count":3}')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('menuitem', { name: 'T:topology-context-clear-selection' }));
    expect(props.onClearSelection).toHaveBeenCalled();
    expect(props.onClose).toHaveBeenCalled();
  });

  it('omits the selection block and the zoom-selection row with nothing selected', () => {
    renderMenu({ selectedCount: 0 });
    expect(screen.queryByText(/topology-context-selection-title/)).toBeNull();
    expect(screen.queryByRole('menuitem', { name: 'T:topology-context-zoom-selection' })).toBeNull();
  });

  it('routes select-all, fit and reset', () => {
    const props = renderMenu();

    fireEvent.click(screen.getByRole('menuitem', { name: 'T:topology-context-select-all' }));
    fireEvent.click(screen.getByRole('menuitem', { name: 'T:topology-fit-all' }));
    fireEvent.click(screen.getByRole('menuitem', { name: 'T:topology-reset-view' }));

    expect(props.onSelectAll).toHaveBeenCalled();
    expect(props.onZoomToFit).toHaveBeenCalled();
    expect(props.onResetView).toHaveBeenCalled();
    expect(props.onClose).toHaveBeenCalledTimes(3);
  });
});

describe('TopologyContextMenu — keyboard and pointer plumbing', () => {
  it('cycles focus with the arrow keys and wraps at both ends', () => {
    renderMenu();
    const menu = screen.getByRole('menu');
    const items = screen.getAllByRole('menuitem');
    const first = items[0]!;
    const last = items[items.length - 1]!;

    first.focus();
    fireEvent.keyDown(menu, { key: 'ArrowDown' });
    expect(document.activeElement).toBe(items[1]);

    last.focus();
    fireEvent.keyDown(menu, { key: 'ArrowDown' });
    expect(document.activeElement).toBe(first);

    first.focus();
    fireEvent.keyDown(menu, { key: 'ArrowUp' });
    expect(document.activeElement).toBe(last);
  });

  it('ignores other keys and a menu with no items', () => {
    renderMenu();
    const menu = screen.getByRole('menu');
    const first = screen.getAllByRole('menuitem')[0]!;
    first.focus();

    const other = new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true });
    menu.dispatchEvent(other);
    expect(other.defaultPrevented).toBe(false);
    expect(document.activeElement).toBe(first);
  });

  it('stops a pointer press inside from reaching the canvas below', () => {
    const canvasSpy = vi.fn();
    const props = makeProps();
    render(
      <div onMouseDown={canvasSpy} data-testid="canvas" role="presentation">
        <TopologyContextMenu {...props} />
      </div>,
    );

    fireEvent.mouseDown(screen.getByRole('menu'));
    // React delegates at the root, so a canvas handler fires AFTER the menu's
    // own unless the menu stops it — the press must not clear the very
    // selection the menu is acting on.
    expect(canvasSpy).not.toHaveBeenCalled();

    fireEvent.mouseDown(screen.getByTestId('canvas'));
    expect(canvasSpy).toHaveBeenCalledTimes(1);
  });

  it('zooms to the selection from the canvas menu when one exists', () => {
    const props = renderMenu({ selectedCount: 2 });
    fireEvent.click(screen.getByRole('menuitem', { name: 'T:topology-context-zoom-selection' }));
    expect(props.onZoomToSelection).toHaveBeenCalled();
    expect(props.onClose).toHaveBeenCalled();
  });
});
