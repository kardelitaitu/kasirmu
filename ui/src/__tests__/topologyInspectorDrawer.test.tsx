// ── TopologyInspectorDrawer — the editor's inspector panel ────────
//
// The drawer is mounted by NodeTopologyEditor only while a node is selected, so
// its own field handlers were reachable ONLY through the editor's suites — and
// those never edit a subtitle, a purpose, a peer group or a hardware address.
// Measured before this file existed: 25/52 statements, 14/29 functions,
// 48/70 branches. The five edit arms listed below were all dark.
//
// This suite mounts the drawer DIRECTLY with spy props. That is the honest
// seam: the drawer's contract is 'call these props', and the editor's suites
// already own the integration (persist-on-blur, dirty tracking, baseline
// revert). Children that own their own contracts (BranchLocationFields,
// WarehouseSettingsCard) and the card registry are replaced with probes so a
// failure here names the drawer.

import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/react';
import type { MutableRefObject } from 'react';
import type { useLocalization } from '@fluent/react';
import { TopologyInspectorDrawer } from '@/features/locations/topologyInspectorDrawer';
import type { TopologyNodeData } from '@/features/locations/nodeTopologyEditorTypes';

// Localized falls back to its children, which is what the drawer's headings
// need here; the FTL text itself is the bundles' contract, not this file's.
vi.mock('@fluent/react', async (importOriginal) => {
  const actual = await importOriginal<Record<string, unknown>>();
  return {
    ...actual,
    Localized: ({ children }: { children?: React.ReactNode }) => <>{children}</>,
  };
});

const branchFieldsProps: Array<Record<string, unknown>> = [];
vi.mock('@/features/locations/topologyBranchLocationFields', () => ({
  BranchLocationFields: (props: Record<string, unknown>) => {
    branchFieldsProps.push(props);
    return <div data-testid="branch-fields" />;
  },
}));

const warehouseCardProps: Array<Record<string, unknown>> = [];
vi.mock('@/features/locations/topologyWarehouseCard', () => ({
  WarehouseSettingsCard: (props: Record<string, unknown>) => {
    warehouseCardProps.push(props);
    return <div data-testid="warehouse-card" />;
  },
}));

vi.mock('@/features/locations/topologyCard', () => ({
  iconForNode: () => () => <span data-testid="node-icon" />,
  SELECTABLE_WORKSPACE_TYPE_KEYS: ['store-pos', 'restaurant-pos'],
  // The label helper is handed the drawer's own translator; calling it here is
  // what exercises the drawer's translator arrow (the real helper does the same).
  workspaceTypeLabel: (key: string, t: (id: string, vars?: Record<string, unknown> | null) => string) =>
    'label:' + t(key, null),
  settingsCardForTypeKey: () => (props: { terminalId?: string; sessionToken?: string }) => (
    <div
      data-testid="workspace-card"
      data-terminal={String(props.terminalId)}
      data-token={props.sessionToken === undefined ? 'absent' : String(props.sessionToken)}
    />
  ),
  topologyUiString: (_l10n: unknown, id: string) => 'ui:' + id,
}));

const l10n = {
  getString: (id: string) => id,
} as unknown as ReturnType<typeof useLocalization>['l10n'];

function node(overrides: Partial<TopologyNodeData> = {}): TopologyNodeData {
  return {
    id: 'n-1',
    type: 'workspace',
    name: 'Counter',
    subtitle: '',
    x: 0,
    y: 0,
    metadata: { typeKey: 'store-pos', purposeKey: 'general' },
    ...overrides,
  };
}

function renderDrawer(selectedNode: TopologyNodeData, overrides: Record<string, unknown> = {}) {
  const setNodes = vi.fn();
  const beginInspectorEdit = vi.fn();
  const persistNodeRename = vi.fn(() => Promise.resolve());
  const duplicateSelection = vi.fn();
  const handleDeleteRequest = vi.fn();
  const handleSetNodeMetadata = vi.fn();
  const clearSelection = vi.fn();
  const renameBaselineRef = { current: null } as MutableRefObject<string | null>;
  // Re-rendering must reuse the SAME spies: a second renderDrawer() call would
  // hand the assertions fresh mocks and the earlier calls would vanish.
  const tree = (selected: TopologyNodeData) => (
    <TopologyInspectorDrawer
      selectedNode={selected}
      l10n={l10n}
      beginInspectorEdit={beginInspectorEdit}
      setNodes={setNodes}
      persistNodeRename={persistNodeRename}
      renameBaselineRef={renameBaselineRef}
      duplicateSelection={duplicateSelection}
      handleDeleteRequest={handleDeleteRequest}
      handleSetNodeMetadata={handleSetNodeMetadata}
      warehouseTierAllowed={Boolean(overrides['warehouseTierAllowed'])}
      sessionToken={(overrides['sessionToken'] as string | null) ?? null}
      clearSelection={clearSelection}
    />
  );
  const view = render(tree(selectedNode));
  return {
    view,
    rerender: (next: TopologyNodeData) => view.rerender(tree(next)),
    setNodes,
    beginInspectorEdit,
    persistNodeRename,
    duplicateSelection,
    handleDeleteRequest,
    handleSetNodeMetadata,
    clearSelection,
    renameBaselineRef,
  };
}

/** Run the last updater setNodes was handed against a draft list. */
function applyUpdater(setNodes: ReturnType<typeof vi.fn>, draft: TopologyNodeData[]) {
  const call = setNodes.mock.calls[setNodes.mock.calls.length - 1];
  const updater = call?.[0] as ((prev: TopologyNodeData[]) => TopologyNodeData[]) | undefined;
  expect(typeof updater).toBe('function');
  return updater ? updater(draft) : draft;
}

describe('TopologyInspectorDrawer — identity fields', () => {
  it('shows the node name, and the type label when the name is blank', () => {
    const named = renderDrawer(node());
    expect(screen.getByRole('heading', { level: 3 })).toHaveTextContent('Counter');
    named.view.unmount();

    // A newly added node has no name yet; the drawer falls back to the type
    // label so the header is never blank.
    renderDrawer(node({ name: '' }));
    expect(screen.getByRole('heading', { level: 3 })).toHaveTextContent(
      'topology-node-type-store-pos',
    );
  });

  it('renders an unknown node type with the muted fallback colour', () => {
    // NodeType is a closed union, so this can only arrive from stored data the
    // editor loaded; the drawer must not paint undefined.
    renderDrawer(node({ type: 'quantum' as never }));
    const badge = document.querySelector('.inspector-type-badge') as HTMLElement;
    expect(badge.style.backgroundColor).toBe('var(--color-fg-muted)');
  });

  it('renames through the shared baseline ref and persists on blur and Enter', () => {
    const { setNodes, beginInspectorEdit, persistNodeRename, renameBaselineRef } = renderDrawer(node());
    const input = screen.getByDisplayValue('Counter');

    fireEvent.focus(input);
    // The baseline is seeded at focus so a rejected rename can revert to what
    // the field held when the operator started typing.
    expect(renameBaselineRef.current).toBe('Counter');

    fireEvent.change(input, { target: { value: 'Front Counter' } });
    expect(beginInspectorEdit).toHaveBeenCalledWith('n-1');
    const updated = applyUpdater(setNodes, [node(), node({ id: 'n-2', name: 'Other' })]);
    expect(updated[0]!.name).toBe('Front Counter');
    expect(updated[1]!.name).toBe('Other');

    fireEvent.blur(input);
    expect(persistNodeRename).toHaveBeenCalledWith('n-1', 'Counter');

    fireEvent.keyDown(input, { key: 'Enter' });
    expect(persistNodeRename).toHaveBeenCalledTimes(2);
    // A keystroke that is not Enter must not commit.
    fireEvent.keyDown(input, { key: 'a' });
    expect(persistNodeRename).toHaveBeenCalledTimes(2);
  });

  it('edits the subtitle in place', () => {
    const { setNodes, beginInspectorEdit } = renderDrawer(node());
    const subtitle = screen.getByLabelText('Subtitle / Location');

    fireEvent.change(subtitle, { target: { value: 'Near the door' } });

    expect(beginInspectorEdit).toHaveBeenCalledWith('n-1');
    const updated = applyUpdater(setNodes, [node()]);
    expect(updated[0]!.subtitle).toBe('Near the door');
  });
});

describe('TopologyInspectorDrawer — workspace fields', () => {
  it('renders the purpose and technical type read-out', () => {
    renderDrawer(node({ metadata: { typeKey: 'restaurant-pos', purposeKey: 'checkout' } }));
    const identity = screen.getByTestId('workspace-identity-fields');
    expect(identity).toHaveTextContent('topology-purpose-checkout');
    expect(identity).toHaveTextContent('restaurant-pos');
  });

  it('writes the purpose and the workspace type into metadata', () => {
    const { setNodes, beginInspectorEdit } = renderDrawer(node());
    const purpose = document.querySelector('.topology-purpose-select') as HTMLSelectElement;
    const typeSelect = document.querySelectorAll('.inspector-select')[0] as HTMLSelectElement;

    fireEvent.change(purpose, { target: { value: 'returns' } });
    expect(beginInspectorEdit).toHaveBeenCalledWith('n-1');
    let updated = applyUpdater(setNodes, [node()]);
    expect(updated[0]!.metadata).toMatchObject({ purposeKey: 'returns', typeKey: 'store-pos' });

    fireEvent.change(typeSelect, { target: { value: 'restaurant-pos' } });
    updated = applyUpdater(setNodes, [node()]);
    expect(updated[0]!.metadata).toMatchObject({ typeKey: 'restaurant-pos', purposeKey: 'general' });
    // The type options come from the registry list, labelled through the
    // topology string helper.
    expect(Array.from(typeSelect.options).map((o) => o.value)).toEqual([
      'store-pos',
      'restaurant-pos',
    ]);
  });

  it('stores a peer group when typed and drops the key when cleared', () => {
    const { setNodes, beginInspectorEdit, rerender } = renderDrawer(node());
    const peer = screen.getByPlaceholderText('topology-workspace-peer-group-placeholder');

    fireEvent.change(peer, { target: { value: 'bar-1' } });
    expect(beginInspectorEdit).toHaveBeenCalledWith('n-1');
    let updated = applyUpdater(setNodes, [node()]);
    expect(updated[0]!.metadata?.['peerGroup']).toBe('bar-1');

    // The field is controlled by the node prop: re-render with the stored
    // value before clearing it, or React's value tracker sees no change and
    // never fires onChange.
    rerender(node({ metadata: { typeKey: 'store-pos', purposeKey: 'general', peerGroup: 'bar-1' } }));
    fireEvent.change(screen.getByPlaceholderText('topology-workspace-peer-group-placeholder'), {
      target: { value: '' },
    });
    updated = applyUpdater(setNodes, [node({ metadata: { peerGroup: 'bar-1' } })]);
    // Cleared means the key is explicitly undefined, not the string ''.
    expect(updated[0]!.metadata?.['peerGroup']).toBeUndefined();
    expect(Object.keys(updated[0]!.metadata ?? {})).toContain('peerGroup');
  });

  it('hands the workspace card the terminal id and only a present token', () => {
    const withoutToken = renderDrawer(node());
    let card = screen.getByTestId('workspace-card');
    expect(card.getAttribute('data-terminal')).toBe('n-1');
    // The adapter spreads the token only when there is one: a null token must
    // not arrive as a prop, or the settings cards treat it as a session value.
    expect(card.getAttribute('data-token')).toBe('absent');
    withoutToken.view.unmount();

    renderDrawer(node(), { sessionToken: 'tok-9' });
    card = screen.getByTestId('workspace-card');
    expect(card.getAttribute('data-token')).toBe('tok-9');
  });
});

describe('TopologyInspectorDrawer — warehouse and hardware fields', () => {
  it('forwards the warehouse node and its tier lock to the card', () => {
    warehouseCardProps.length = 0;
    const handleSetNodeMetadata = vi.fn();
    render(
      <TopologyInspectorDrawer
        selectedNode={node({ type: 'warehouse', name: 'Gudang' })}
        l10n={l10n}
        beginInspectorEdit={vi.fn()}
        setNodes={vi.fn()}
        persistNodeRename={vi.fn(() => Promise.resolve())}
        renameBaselineRef={{ current: null }}
        duplicateSelection={vi.fn()}
        handleDeleteRequest={vi.fn()}
        handleSetNodeMetadata={handleSetNodeMetadata}
        warehouseTierAllowed={false}
        sessionToken={null}
        clearSelection={vi.fn()}
      />,
    );
    expect(screen.getByTestId('warehouse-card')).toBeInTheDocument();
    expect(warehouseCardProps[0]).toMatchObject({
      capacityLocked: true,
      onChange: handleSetNodeMetadata,
    });
    expect((warehouseCardProps[0]?.['node'] as TopologyNodeData).id).toBe('n-1');
  });

  it('edits the hardware device type and connection address', () => {
    const { setNodes, beginInspectorEdit } = renderDrawer(
      node({ type: 'hardware', name: 'Printer', metadata: {} }),
    );
    expect(screen.getByTestId('hardware-inspector')).toBeInTheDocument();
    const deviceType = document.querySelector('.inspector-select') as HTMLSelectElement;
    const address = screen.getByPlaceholderText('topology-inspector-device-address-placeholder');

    fireEvent.change(deviceType, { target: { value: 'cash-drawer' } });
    expect(beginInspectorEdit).toHaveBeenCalledWith('n-1');
    let updated = applyUpdater(setNodes, [node({ type: 'hardware', metadata: {} })]);
    expect(updated[0]!.metadata?.['deviceType']).toBe('cash-drawer');

    fireEvent.change(address, { target: { value: 'usb://0' } });
    updated = applyUpdater(setNodes, [node({ type: 'hardware', metadata: {} })]);
    expect(updated[0]!.metadata?.['deviceAddress']).toBe('usb://0');
  });

  it('paints the telemetry badge with its status class', () => {
    renderDrawer(
      node({ type: 'hardware', telemetryBadge: 'Offline', telemetryStatus: 'offline', metadata: {} }),
    );
    const badge = document.querySelector('.node-telemetry-badge') as HTMLElement;
    expect(badge).toHaveTextContent('Offline');
    expect(badge.className).toContain('telemetry-offline');
  });
});

describe('TopologyInspectorDrawer — branch node and actions', () => {
  it('gives the branch fields the store profile id, falling back to the node id', () => {
    branchFieldsProps.length = 0;
    const first = renderDrawer(node({ type: 'store', storeProfileId: 'profile-7' }));
    expect(branchFieldsProps[0]).toMatchObject({ nodeId: 'profile-7' });
    // A store node that has never been linked to a profile uses its own id, so
    // the fields still have an identity to write against.
    expect(screen.getByTestId('branch-fields')).toBeInTheDocument();
    first.view.unmount();

    branchFieldsProps.length = 0;
    renderDrawer(node({ type: 'store' }));
    expect(branchFieldsProps[0]).toMatchObject({ nodeId: 'n-1' });
  });

  it('shows the anchor badge instead of duplicate and delete for a store node', () => {
    renderDrawer(node({ type: 'store' }));
    expect(document.querySelector('.inspector-anchor-badge')).not.toBeNull();
    expect(screen.queryByText('Duplicate')).toBeNull();
    expect(screen.queryByText('Delete')).toBeNull();
  });

  it('wires duplicate, delete and close on a non-store node', () => {
    const { duplicateSelection, handleDeleteRequest, clearSelection } = renderDrawer(node());

    fireEvent.click(screen.getByText('Duplicate'));
    expect(duplicateSelection).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByText('Delete'));
    expect(handleDeleteRequest).toHaveBeenCalledTimes(1);

    fireEvent.click(document.querySelector('.inspector-close-btn') as HTMLElement);
    expect(clearSelection).toHaveBeenCalledTimes(1);
  });
});
