//! Direct tests for the topology editor's import/export and template handlers
//! (round 120).
//!
//! useTopologyEditorIo owns six handlers the editor suites only press through
//! the header. Every dependency is passed IN, so the hook is driven through
//! renderHook; the real topologyExport helpers are used (their own suite
//! covers the envelope format), so this file proves the WIRING: which toast a
//! refusal raises, that a bad paste cannot half-load the canvas, and that a
//! template load lands as exactly one undo entry.

import { act, renderHook } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { TopologyEditorIoDeps } from '@/features/locations/nodeTopologyEditorIo';
import { useTopologyEditorIo } from '@/features/locations/nodeTopologyEditorIo';
import {
  listTemplates,
  saveTemplate,
  serializeTopology,
} from '@/features/locations/topologyExport';
import type {
  TopologyNodeData,
  TopologyWireData,
} from '@/features/locations/nodeTopologyEditorTypes';

const NODE: TopologyNodeData = { id: 'n-1', type: 'store', name: 'Branch', x: 0, y: 0 };
const NODE_2: TopologyNodeData = { id: 'n-2', type: 'workspace', name: 'Pos', x: 200, y: 0 };
const WIRE: TopologyWireData = {
  id: 'w-1',
  fromNodeId: 'n-1',
  toNodeId: 'n-2',
  direction: 'one-way',
};

type Clipboard = { writeText?: (value: string) => Promise<void>; readText?: () => Promise<string> };

function installClipboard(clipboard: Clipboard | null) {
  Object.defineProperty(navigator, 'clipboard', { value: clipboard, configurable: true });
}

function makeDeps(over: Partial<TopologyEditorIoDeps> = {}): TopologyEditorIoDeps {
  const deps: TopologyEditorIoDeps = {
    nodes: [NODE, NODE_2],
    wires: [WIRE],
    addToast: vi.fn(),
    l10nRef: { current: { getString: (id: string) => id } as unknown as TopologyEditorIoDeps['l10nRef']['current'] },
    pushHistory: vi.fn(),
    setNodes: vi.fn(),
    setWires: vi.fn(),
    setTemplateSaveOpen: vi.fn(),
    setTemplateName: vi.fn(),
    setTemplatesOpen: vi.fn(),
    setSavedTemplates: vi.fn(),
  };
  return { ...deps, ...over };
}

const toasts = (deps: TopologyEditorIoDeps) =>
  vi.mocked(deps.addToast).mock.calls.map(([toast]) => ({
    message: toast.message as string,
    type: toast.type as string,
  }));

beforeEach(() => {
  localStorage.clear();
  installClipboard(null);
});

describe('useTopologyEditorIo - export', () => {
  it('warns instead of throwing when the clipboard cannot be written', async () => {
    const deps = makeDeps();
    const { result } = renderHook(() => useTopologyEditorIo(deps));
    await act(async () => {
      await result.current.handleExport();
    });
    expect(toasts(deps)).toEqual([
      { message: 'topology-toast-clipboard-unavailable', type: 'warning' },
    ]);
  });

  it('copies the versioned envelope and says so', async () => {
    const writeText = vi.fn(async () => undefined);
    installClipboard({ writeText });
    const deps = makeDeps();
    const { result } = renderHook(() => useTopologyEditorIo(deps));
    await act(async () => {
      await result.current.handleExport();
    });
    expect(writeText).toHaveBeenCalledWith(serializeTopology([NODE, NODE_2], [WIRE]));
    expect(toasts(deps)).toEqual([
      { message: 'topology-toast-export-copied', type: 'info' },
    ]);
  });

  it('treats a refused write as an unavailable clipboard', async () => {
    const writeText = vi.fn(async () => {
      throw new Error('denied');
    });
    installClipboard({ writeText });
    const deps = makeDeps();
    const { result } = renderHook(() => useTopologyEditorIo(deps));
    await act(async () => {
      await result.current.handleExport();
    });
    expect(toasts(deps)).toEqual([
      { message: 'topology-toast-clipboard-unavailable', type: 'warning' },
    ]);
  });
});

describe('useTopologyEditorIo - import', () => {
  it('warns when the clipboard cannot be read', async () => {
    const deps = makeDeps();
    const { result } = renderHook(() => useTopologyEditorIo(deps));
    await act(async () => {
      await result.current.handleImport();
    });
    expect(toasts(deps)).toEqual([
      { message: 'topology-toast-clipboard-unavailable', type: 'warning' },
    ]);
    expect(deps.pushHistory).not.toHaveBeenCalled();
  });

  it('reports a refused read as an invalid paste', async () => {
    installClipboard({
      readText: async () => {
        throw new Error('denied');
      },
    });
    const deps = makeDeps();
    const { result } = renderHook(() => useTopologyEditorIo(deps));
    await act(async () => {
      await result.current.handleImport();
    });
    expect(toasts(deps)).toEqual([
      { message: 'topology-toast-import-invalid', type: 'warning' },
    ]);
  });

  it('leaves the canvas untouched for a payload it cannot parse', async () => {
    installClipboard({ readText: async () => 'not json at all' });
    const deps = makeDeps();
    const { result } = renderHook(() => useTopologyEditorIo(deps));
    await act(async () => {
      await result.current.handleImport();
    });
    expect(toasts(deps)).toEqual([
      { message: 'topology-toast-import-invalid', type: 'warning' },
    ]);
    expect(deps.pushHistory).not.toHaveBeenCalled();
    expect(deps.setNodes).not.toHaveBeenCalled();
    expect(deps.setWires).not.toHaveBeenCalled();
  });

  it('replaces the canvas under one undo entry', async () => {
    const envelope = serializeTopology([NODE, NODE_2], [WIRE]);
    installClipboard({ readText: async () => envelope });
    const deps = makeDeps();
    const { result } = renderHook(() => useTopologyEditorIo(deps));
    await act(async () => {
      await result.current.handleImport();
    });
    expect(deps.pushHistory).toHaveBeenCalledTimes(1);
    expect(deps.setNodes).toHaveBeenCalledWith([NODE, NODE_2]);
    expect(deps.setWires).toHaveBeenCalledWith([WIRE]);
    expect(toasts(deps)).toEqual([
      { message: 'topology-toast-import-ok', type: 'info' },
    ]);
  });
});

describe('useTopologyEditorIo - templates', () => {
  it('keeps the save popover open on an empty name', () => {
    const deps = makeDeps();
    const { result } = renderHook(() => useTopologyEditorIo(deps));
    act(() => {
      result.current.handleSaveTemplate('   ');
    });
    expect(deps.setTemplateSaveOpen).not.toHaveBeenCalled();
    expect(deps.addToast).not.toHaveBeenCalled();
    expect(listTemplates()).toEqual([]);
  });

  it('saves, closes the popover and clears the name', () => {
    const deps = makeDeps();
    const { result } = renderHook(() => useTopologyEditorIo(deps));
    act(() => {
      result.current.handleSaveTemplate('Floor plan');
    });
    expect(listTemplates()).toEqual(['Floor plan']);
    expect(deps.setTemplateSaveOpen).toHaveBeenCalledWith(false);
    expect(deps.setTemplateName).toHaveBeenCalledWith('');
    expect(toasts(deps)).toEqual([
      { message: 'topology-toast-template-saved', type: 'info' },
    ]);
  });

  it('ignores a template that is not there', () => {
    const deps = makeDeps();
    const { result } = renderHook(() => useTopologyEditorIo(deps));
    act(() => {
      result.current.handleLoadTemplate('missing');
    });
    expect(deps.pushHistory).not.toHaveBeenCalled();
    expect(deps.setNodes).not.toHaveBeenCalled();
    expect(deps.addToast).not.toHaveBeenCalled();
  });

  it('loads a saved template as one undo entry and closes the popover', () => {
    saveTemplate('Floor plan', [NODE, NODE_2], [WIRE]);
    const deps = makeDeps();
    const { result } = renderHook(() => useTopologyEditorIo(deps));
    act(() => {
      result.current.handleLoadTemplate('Floor plan');
    });
    expect(deps.pushHistory).toHaveBeenCalledTimes(1);
    expect(deps.setNodes).toHaveBeenCalledWith([NODE, NODE_2]);
    expect(deps.setWires).toHaveBeenCalledWith([WIRE]);
    expect(deps.setTemplatesOpen).toHaveBeenCalledWith(false);
    expect(toasts(deps)).toEqual([
      { message: 'topology-toast-import-ok', type: 'info' },
    ]);
  });

  it('re-lists after a delete and after opening the popover', () => {
    saveTemplate('Floor plan', [NODE, NODE_2], [WIRE]);
    const deps = makeDeps();
    const { result } = renderHook(() => useTopologyEditorIo(deps));
    act(() => {
      result.current.openTemplates();
    });
    expect(deps.setSavedTemplates).toHaveBeenCalledWith(['Floor plan']);
    const toggle = vi.mocked(deps.setTemplatesOpen).mock.calls[0]?.[0] as (value: boolean) => boolean;
    expect(toggle(false)).toBe(true);
    expect(toggle(true)).toBe(false);

    act(() => {
      result.current.handleDeleteTemplate('Floor plan');
    });
    expect(listTemplates()).toEqual([]);
    expect(deps.setSavedTemplates).toHaveBeenLastCalledWith([]);
    expect(toasts(deps)).toContainEqual({
      message: 'topology-toast-template-deleted',
      type: 'info',
    });
  });
});