import { describe, it, expect, vi } from 'vitest';
import { useRef, useState } from 'react';
import { render, fireEvent, act } from '@testing-library/react';
import type { TopologyNodeData, TopologyWireData } from '@/features/locations/NodeTopologyEditor';
import {
  useTopologyEditorNodeRename,
  useTopologyEditorWireRename,
} from '@/features/locations/nodeTopologyEditorRename';

/**
 * The rename machinery's guard layer, driven directly through the two hooks.
 *
 * Why a dedicated suite: the six editor suites all exercise rename through the
 * canvas, so they only ever reach the arms a CLICK can produce. Every early
 * return here answers a question the canvas cannot ask — an id that is no longer
 * on the canvas, a node whose type has no parent handler, a commit that arrives
 * after a cancel, a blur-commit with nothing to return focus to — and each of
 * them is the difference between 'the operator sees an error' and 'the operator's
 * typing quietly disappears'.
 */

const NODES: TopologyNodeData[] = [
  { id: 'store-1', type: 'store', name: 'Downtown', x: 80, y: 140 },
  { id: 'ws-1', type: 'workspace', name: 'POS #1', x: 400, y: 80 },
  { id: 'wh-1', type: 'warehouse', name: 'Stock Room', x: 680, y: 140 },
];

const WIRES: TopologyWireData[] = [
  { id: 'w1', fromNodeId: 'store-1', toNodeId: 'ws-1', direction: 'one-way', label: 'Stock' },
  // No label: the optional field is what the rename compares against,
  // so the absent case is a different arm from an empty string.
  { id: 'w2', fromNodeId: 'store-1', toNodeId: 'ws-1', direction: 'two-way' },
];

type NodeRenameApi = ReturnType<typeof useTopologyEditorNodeRename> & { nodes: TopologyNodeData[] };
type WireRenameApi = ReturnType<typeof useTopologyEditorWireRename> & { wires: TopologyWireData[] };


describe('node rename guards', () => {
  let probe: NodeRenameApi | null = null;

  function NodeHarness({
    onRenameBranch,
    onRenameWorkspace,
  }: {
    onRenameBranch?: ((id: string, name: string) => Promise<boolean> | boolean | void) | undefined;
    onRenameWorkspace?: ((id: string, name: string) => Promise<boolean> | boolean | void) | undefined;
  }) {
    const [nodes, setNodes] = useState<TopologyNodeData[]>(NODES);
    const nodesRef = useRef<TopologyNodeData[]>(nodes);
    nodesRef.current = nodes;
    const api = useTopologyEditorNodeRename({ nodes, setNodes, nodesRef, onRenameBranch, onRenameWorkspace });
    probe = { ...api, nodes };
    return (
      <div>
        <div className="topology-node" data-node-id="store-1" tabIndex={-1}>store card</div>
        <button type="button" data-testid="start-store" onClick={() => api.startNodeRename('store-1')}>s</button>
        <button type="button" data-testid="start-ghost" onClick={() => api.startNodeRename('ghost')}>g</button>
        <button type="button" data-testid="commit-blur" onClick={() => { void api.commitNodeRename('store-1'); }}>cb</button>
        <button type="button" data-testid="commit-key" onClick={() => { void api.commitNodeRename('store-1', true); }}>ck</button>
      </div>
    );
  }

  it('ignores a start request for an id that is no longer on the canvas', () => {
    render(<NodeHarness onRenameBranch={() => true} />);
    fireEvent.click(document.querySelector('[data-testid="start-ghost"]')!);
    expect(probe!.renamingNodeId).toBeNull();
    expect(probe!.renameDraft).toBe('');
  });

  it('refuses to persist for a node that disappeared between focus and blur', async () => {
    const branch = vi.fn(() => true);
    render(<NodeHarness onRenameBranch={branch} />);
    await act(async () => { await probe!.persistNodeRename('ghost', 'Renamed'); });
    expect(branch).not.toHaveBeenCalled();
  });

  it('refuses to persist when the node type has no parent handler at all', async () => {
    // A warehouse routes through onRenameWorkspace, so the missing-handler arm
    // needs a harness with NEITHER callback: a host that renders the canvas
    // read-only still mounts the body-config inputs these persist from.
    render(<NodeHarness />);
    await act(async () => { await probe!.persistNodeRename('wh-1', 'Renamed'); });
    expect(probe!.nodes.find((n) => n.id === 'wh-1')!.name).toBe('Stock Room');
  });

  it('restores the authoritative name when the parent refuses and no baseline was recorded', async () => {
    const workspace = vi.fn(() => false);
    render(<NodeHarness onRenameWorkspace={workspace} />);
    await act(async () => { await probe!.persistNodeRename('ws-1', 'Kitchen'); });
    expect(workspace).toHaveBeenCalledWith('ws-1', 'Kitchen');
    // The false return means the parent already toasted; keeping the edited name
    // would be silently reverted by the next authoritative refresh anyway, so the
    // canvas goes back to the focus-time name NOW.
    expect(probe!.nodes.find((n) => n.id === 'ws-1')!.name).toBe('POS #1');
  });

  it('records the accepted name as the new baseline so a second identical blur writes nothing', async () => {
    const workspace = vi.fn(async () => true);
    render(<NodeHarness onRenameWorkspace={workspace} />);
    await act(async () => { await probe!.persistNodeRename('ws-1', 'Kitchen'); });
    await act(async () => { await probe!.persistNodeRename('ws-1', 'Kitchen'); });
    expect(workspace).toHaveBeenCalledTimes(1);
    // The accepted name becomes the baseline; the RENDERED name is the parent's
    // to confirm on its next authoritative refresh, so the canvas is unchanged here.
    expect(probe!.renameBaselineRef.current).toBe('Kitchen');
  });

  it('closes silently on an unchanged name and does NOT steal focus back on a blur', async () => {
    const branch = vi.fn(() => true);
    render(<NodeHarness onRenameBranch={branch} />);
    fireEvent.click(document.querySelector('[data-testid="start-store"]')!);
    expect(probe!.renamingNodeId).toBe('store-1');
    await act(async () => { await probe!.commitNodeRename('store-1'); });
    expect(branch).not.toHaveBeenCalled();
    expect(probe!.renamingNodeId).toBeNull();
    expect(document.activeElement).not.toBe(document.querySelector('.topology-node'));
  });

  it('returns focus to the card after a keyboard close', async () => {
    const branch = vi.fn(() => true);
    render(<NodeHarness onRenameBranch={branch} />);
    fireEvent.click(document.querySelector('[data-testid="start-store"]')!);
    await act(async () => { await probe!.commitNodeRename('store-1', true); });
    // An unchanged name is a silent close, so nothing is written — but the close is
    // still keyboard-driven and must hand focus back to the card.
    expect(branch).not.toHaveBeenCalled();
    // Unchanged name still counts as a keyboard close, so the operator lands back
    // on the node card rather than on the canvas body.
    expect(document.activeElement).toBe(document.querySelector('.topology-node'));
  });

  it('opens with the live name as the draft, so Escape restores nothing', () => {
    render(<NodeHarness onRenameBranch={() => true} />);
    fireEvent.click(document.querySelector('[data-testid="start-store"]')!);
    expect(probe!.renameDraft).toBe('Downtown');
    act(() => { probe!.cancelNodeRename(); });
    expect(probe!.renamingNodeId).toBeNull();
    expect(probe!.renameDraft).toBe('');
  });
});

describe('wire rename guards', () => {
  let probe: WireRenameApi | null = null;

  function WireHarness({ pushHistory }: { pushHistory: () => void }) {
    const [wires, setWires] = useState<TopologyWireData[]>(WIRES);
    const api = useTopologyEditorWireRename({ wires, setWires, pushHistory });
    probe = { ...api, wires };
    return (
      <div>
        <div className="wire-hitbox" data-wire-id="w1" tabIndex={-1}>w1</div>
        <div className="wire-hitbox" data-wire-id="w2" tabIndex={-1}>w2</div>
        <button type="button" data-testid="start-w1" onClick={() => api.startWireRename('w1')}>s</button>
        <button type="button" data-testid="start-ghost" onClick={() => api.startWireRename('ghost')}>g</button>
        <button type="button" data-testid="draft-new" onClick={() => api.setWireRenameDraft('Main Link')}>dn</button>
        <button type="button" data-testid="draft-empty" onClick={() => api.setWireRenameDraft('   ')}>de</button>
        <button type="button" data-testid="commit-blur" onClick={() => api.commitWireRename('w1')}>cb</button>
        <button type="button" data-testid="commit-key" onClick={() => api.commitWireRename('w1', true)}>ck</button>
        <button type="button" data-testid="start-w2" onClick={() => api.startWireRename('w2')}>s2</button>
        <button type="button" data-testid="commit-w2-key" onClick={() => api.commitWireRename('w2', true)}>c2</button>
        <button type="button" data-testid="commit-ghost" onClick={() => api.commitWireRename('ghost')}>cg</button>
        <button type="button" data-testid="cancel" onClick={() => api.cancelWireRename()}>c</button>
      </div>
    );
  }

  it('commits a new label as ONE undo entry and returns focus on a keyboard close', () => {
    const pushHistory = vi.fn();
    render(<WireHarness pushHistory={pushHistory} />);
    fireEvent.click(document.querySelector('[data-testid="start-w1"]')!);
    fireEvent.click(document.querySelector('[data-testid="draft-new"]')!);
    fireEvent.click(document.querySelector('[data-testid="commit-key"]')!);
    expect(pushHistory).toHaveBeenCalledTimes(1);
    expect(probe!.wires[0]!.label).toBe('Main Link');
    expect(probe!.renamingWireId).toBeNull();
    expect(document.activeElement).toBe(document.querySelector('.wire-hitbox'));
  });

  it('deletes the label key when the draft is emptied (the label is optional)', () => {
    const pushHistory = vi.fn();
    render(<WireHarness pushHistory={pushHistory} />);
    fireEvent.click(document.querySelector('[data-testid="start-w1"]')!);
    fireEvent.click(document.querySelector('[data-testid="draft-empty"]')!);
    fireEvent.click(document.querySelector('[data-testid="commit-blur"]')!);
    expect(pushHistory).toHaveBeenCalledTimes(1);
    expect(Object.prototype.hasOwnProperty.call(probe!.wires[0], 'label')).toBe(false);
  });

  it('closes with no undo entry when the draft matches the current label', () => {
    const pushHistory = vi.fn();
    render(<WireHarness pushHistory={pushHistory} />);
    fireEvent.click(document.querySelector('[data-testid="start-w1"]')!);
    fireEvent.click(document.querySelector('[data-testid="commit-blur"]')!);
    expect(pushHistory).not.toHaveBeenCalled();
    expect(probe!.wires[0]!.label).toBe('Stock');
    expect(probe!.renamingWireId).toBeNull();
  });

  it('refuses a commit that arrives after a cancel', () => {
    const pushHistory = vi.fn();
    render(<WireHarness pushHistory={pushHistory} />);
    fireEvent.click(document.querySelector('[data-testid="start-w1"]')!);
    fireEvent.click(document.querySelector('[data-testid="draft-new"]')!);
    fireEvent.click(document.querySelector('[data-testid="cancel"]')!);
    fireEvent.click(document.querySelector('[data-testid="commit-blur"]')!);
    expect(pushHistory).not.toHaveBeenCalled();
    expect(probe!.wires[0]!.label).toBe('Stock');
  });

  it('treats an absent label as empty on a keyboard close and hands focus back', () => {
    const pushHistory = vi.fn();
    render(<WireHarness pushHistory={pushHistory} />);
    fireEvent.click(document.querySelector('[data-testid="start-w2"]')!);
    expect(probe!.wireRenameDraft).toBe('');
    fireEvent.click(document.querySelector('[data-testid="commit-w2-key"]')!);
    expect(pushHistory).not.toHaveBeenCalled();
    expect(Object.prototype.hasOwnProperty.call(probe!.wires[1], 'label')).toBe(false);
    expect(document.activeElement).toBe(document.querySelector('[data-wire-id="w2"]'));
  });

  it('opens an empty draft for a wire that vanished, and a blank commit closes silently', () => {
    const pushHistory = vi.fn();
    render(<WireHarness pushHistory={pushHistory} />);
    fireEvent.click(document.querySelector('[data-testid="start-ghost"]')!);
    expect(probe!.renamingWireId).toBe('ghost');
    expect(probe!.wireRenameDraft).toBe('');
    fireEvent.click(document.querySelector('[data-testid="commit-ghost"]')!);
    expect(pushHistory).not.toHaveBeenCalled();
    expect(probe!.renamingWireId).toBeNull();
  });
});
