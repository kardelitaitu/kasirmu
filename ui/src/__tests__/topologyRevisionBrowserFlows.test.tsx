// ── Deploy history: pinning, stale reads and the detail's four shapes ──
//
// The sibling suite drives the browser against the real dev-mock, which is the
// right basis for what the BACKEND returns but cannot express a late answer, a
// vanished row or a revision whose graph was pruned. This file replaces the three
// API calls so each of those shapes is staged exactly:
//
// - a LIST read that rejects (the panel must say so, not spin),
// - a pin that answers not-found (the row vanished under the operator),
// - two selects in flight where the OLDER answer lands last (restoring the wrong
//   revision is the hazard the sequence guard exists for),
// - a deflated / not-found / old-contract revision.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { fireEvent, render, screen, waitFor, act } from '@testing-library/react';
import type * as FluentReact from '@fluent/react';
import type { TopologyRevisionGraph, TopologyRevisionSummary } from '@/api/topology';
import type { TopologyData } from '@/api/topology';

const apiMocks = vi.hoisted(() => ({
  listTopologyRevisions: vi.fn(),
  loadTopologyRevision: vi.fn(),
  pinTopologyRevision: vi.fn(),
}));

vi.mock('@/api/topology', () => ({
  listTopologyRevisions: apiMocks.listTopologyRevisions,
  loadTopologyRevision: apiMocks.loadTopologyRevision,
  pinTopologyRevision: apiMocks.pinTopologyRevision,
}));

const l10nBox = vi.hoisted(() => ({
  bundles: [{ locales: ['en'] }] as Array<{ locales?: string[] }>,
}));

const EN: Record<string, string> = {
  'topology-rev-browser-title': 'Deploy History',
  'topology-rev-browser-close': 'Close deploy history',
  'topology-rev-browser-loading': 'Loading history…',
  'topology-rev-browser-loading-one': 'Loading revision…',
  'topology-rev-browser-empty': 'Nothing has been applied to this branch yet.',
  'topology-rev-browser-no-note': 'No note',
  'topology-rev-browser-counts': '{ $nodes } nodes · { $wires } wires',
  'topology-rev-browser-identical': 'Same configuration as now',
  'topology-rev-browser-pruned': 'Snapshot pruned — record kept',
  'topology-rev-browser-pin': 'Pin this revision',
  'topology-rev-browser-unpin': 'Unpin this revision',
  'topology-rev-browser-not-found': 'This revision is no longer present.',
  'topology-rev-browser-preview': 'Show on canvas',
  'topology-rev-browser-restore': 'Restore to editor',
  'topology-rev-browser-restoring': 'Loading draft…',
  'topology-rev-browser-error-detail': 'Could not load this revision',
  'topology-rev-browser-deflated-body': 'pruned by retention',
  'topology-rev-browser-deflated-remedy': 'Pin a retained revision instead.',
  'topology-rev-browser-restore-aria': 'Load revision { $revision } onto the editor',
  'topology-rev-browser-detail-title': 'Revision { $revision }',
  'topology-rev-browser-old-contract': "Recorded under contract version { $version }; today's is { $current }.",
  'topology-rev-browser-diff-summary': '{ $count } changes since this deploy',
  'topology-rev-browser-geometry': '{ $moved } moved, { $rerouted } rerouted',
  'topology-rev-browser-counts': '{ $nodes } nodes · { $wires } wires',
  'topology-rev-browser-identical': 'Same configuration as now',
};

vi.mock('@fluent/react', async () => {
  const actual = await vi.importActual<typeof FluentReact>('@fluent/react');
  return {
    ...actual,
    Localized: ({ children }: { id: string; children: React.ReactNode }) => <>{children}</>,
    useLocalization: () => ({
      l10n: {
        bundles: l10nBox.bundles,
        getString: (key: string, vars?: Record<string, string | number>) => {
          let out = EN[key] ?? key;
          if (vars) {
            for (const [k, v] of Object.entries(vars)) {
              // FTL holes arrive in the authored '{ $name }' form; this stub also
              // accepts the brace form the component's fallback strings use.
              out = out.replaceAll('{ $' + k + ' }', String(v)).replaceAll('{' + k + '}', String(v));
            }
          }
          return out;
        },
      },
    }),
  };
});

import TopologyRevisionBrowser from '@/features/locations/TopologyRevisionBrowser';

const TOKEN = 'tok';

const summary = (over: Partial<TopologyRevisionSummary> = {}): TopologyRevisionSummary => ({
  revision: 7,
  changeNote: 'moved the till',
  publishedAt: '2026-12-27T05:00:00.000Z',
  publishedBy: 'ana',
  pinned: false,
  nodeCount: 2,
  wireCount: 1,
  workspaceCreations: 0,
  restorable: true,
  ...over,
} as unknown as TopologyRevisionSummary);

const graph = (over: Partial<TopologyRevisionGraph> = {}): TopologyRevisionGraph => ({
  status: 'restorable',
  revision: 7,
  changeNote: 'moved the till',
  publishedAt: '2026-12-27T05:00:00.000Z',
  publishedBy: 'ana',
  contractSchemaVersion: 2,
  diagram: { nodes: [{ id: 'a', type: 'store', name: 'Alpha', x: 0, y: 0 }], wires: [] },
  ...over,
} as unknown as TopologyRevisionGraph);

const renderBrowser = (props: Partial<React.ComponentProps<typeof TopologyRevisionBrowser>> = {}) =>
  render(
    <TopologyRevisionBrowser
      sessionToken={TOKEN}
      currentGraph={{ nodes: [{ id: 'a', type: 'store', name: 'Alpha', x: 0, y: 0 }], wires: [] } as unknown as TopologyData}
      onClose={() => {}}
      onPreview={() => {}}
      {...props}
    />,
  );

beforeEach(() => {
  apiMocks.listTopologyRevisions.mockReset();
  apiMocks.loadTopologyRevision.mockReset();
  apiMocks.pinTopologyRevision.mockReset();
  l10nBox.bundles = [{ locales: ['en'] }];
  apiMocks.listTopologyRevisions.mockResolvedValue([summary()]);
});

const rows = () => document.querySelectorAll('.topology-rev-browser-row');

describe('TopologyRevisionBrowser — the list read', () => {
  it('asks for an explicit page size and the branch it was given', async () => {
    renderBrowser({ branchId: 'branch-9' });
    await waitFor(() => expect(rows()).toHaveLength(1));
    // The row counts render as copy, not the raw topology-rev-browser-counts key.
    expect(screen.getByText('2 nodes · 1 wires')).toBeInTheDocument();
    expect(apiMocks.listTopologyRevisions).toHaveBeenCalledWith(TOKEN, 'branch-9', 50);
  });

  it('reports a refused read instead of leaving the spinner up', async () => {
    apiMocks.listTopologyRevisions.mockRejectedValueOnce(new Error('db locked'));
    renderBrowser();
    const alert = await waitFor(() => {
      const found = document.querySelector('.topology-rev-browser-error');
      expect(found).not.toBeNull();
      return found as HTMLElement;
    });
    // ERR-10: the IPC text never reaches the merchant.
    expect(alert.textContent).not.toContain('db locked');
    expect(screen.queryByText('Loading history…')).toBeNull();
  });

  it('says nothing has been applied when the branch has no history', async () => {
    apiMocks.listTopologyRevisions.mockResolvedValue([]);
    renderBrowser();
    await waitFor(() => expect(screen.getByText('Nothing has been applied to this branch yet.')).toBeInTheDocument());
    expect(rows()).toHaveLength(0);
  });

  it('shows No note for a deploy without a change note', async () => {
    apiMocks.listTopologyRevisions.mockResolvedValue([summary({ changeNote: '' })]);
    renderBrowser();
    await waitFor(() => expect(screen.getByText('No note')).toBeInTheDocument());
  });

  it('prints an unparsable timestamp verbatim', async () => {
    apiMocks.listTopologyRevisions.mockResolvedValue([summary({ publishedAt: 'not-a-date' })]);
    renderBrowser();
    await waitFor(() => expect(document.querySelector('.topology-rev-browser-meta')?.textContent).toContain('not-a-date'));
  });

  it('falls back to the English spelling when the bundle names no locale', async () => {
    l10nBox.bundles = [{}];
    renderBrowser();
    await waitFor(() => expect(document.querySelector('.topology-rev-browser-meta')?.textContent).toMatch(/Dec|12/));
  });
});

describe('TopologyRevisionBrowser — pinning', () => {
  it('flips the row state from the answer, not from the request', async () => {
    apiMocks.pinTopologyRevision.mockResolvedValue({ status: 'updated', pinned: true, restorable: true });
    renderBrowser();
    await waitFor(() => expect(rows()).toHaveLength(1));
    fireEvent.click(document.querySelector('.topology-rev-browser-pin') as HTMLElement);
    await waitFor(() => {
      const pin = document.querySelector('.topology-rev-browser-pin') as HTMLElement;
      expect(pin).toHaveAttribute('aria-pressed', 'true');
      expect(pin).toHaveTextContent('★');
    });
    expect(apiMocks.pinTopologyRevision).toHaveBeenCalledWith(TOKEN, 7, true, undefined);
  });

  it('keeps the pin disabled while the round trip runs', async () => {
    let release: ((v: unknown) => void) | null = null;
    apiMocks.pinTopologyRevision.mockImplementation(() => new Promise((resolve) => { release = resolve; }));
    renderBrowser();
    await waitFor(() => expect(rows()).toHaveLength(1));
    const pin = document.querySelector('.topology-rev-browser-pin') as HTMLElement;
    fireEvent.click(pin);
    await waitFor(() => expect(pin).toBeDisabled());
    await act(async () => { release?.({ status: 'updated', pinned: true, restorable: true }); await Promise.resolve(); });
    await waitFor(() => expect(document.querySelector('.topology-rev-browser-pin')).toBeEnabled());
  });

  it('re-reads the history when the row vanished under the operator', async () => {
    apiMocks.pinTopologyRevision.mockResolvedValue({ status: 'not-found', pinned: false, restorable: true });
    renderBrowser();
    await waitFor(() => expect(rows()).toHaveLength(1));
    expect(apiMocks.listTopologyRevisions).toHaveBeenCalledTimes(1);
    fireEvent.click(document.querySelector('.topology-rev-browser-pin') as HTMLElement);
    await waitFor(() => expect(apiMocks.listTopologyRevisions).toHaveBeenCalledTimes(2));
  });

  it('updates the open detail row as well, so an unpin is visible beside the graph', async () => {
    apiMocks.loadTopologyRevision.mockResolvedValue(graph());
    apiMocks.pinTopologyRevision.mockResolvedValue({ status: 'updated', pinned: true, restorable: true });
    renderBrowser();
    await waitFor(() => expect(rows()).toHaveLength(1));
    fireEvent.click(document.querySelector('.topology-rev-browser-row-main') as HTMLElement);
    await waitFor(() => expect(document.querySelector('.topology-rev-browser-detail')).not.toBeNull());
    fireEvent.click(document.querySelector('.topology-rev-browser-pin') as HTMLElement);
    await waitFor(() => expect(screen.getAllByText('Show on canvas')).toHaveLength(1));
    expect(document.querySelector('.topology-rev-browser-pin')).toHaveAttribute('aria-pressed', 'true');
  });
});

describe('TopologyRevisionBrowser — the detail', () => {
  it('ignores an older answer that lands after a newer one', async () => {
    apiMocks.listTopologyRevisions.mockResolvedValue([summary({ revision: 7 }), summary({ revision: 9, changeNote: 'newer deploy' })]);
    let releaseOld: ((v: unknown) => void) | null = null;
    apiMocks.loadTopologyRevision
      .mockImplementationOnce(() => new Promise((resolve) => { releaseOld = resolve; }))
      .mockResolvedValueOnce(graph({ revision: 9, diagram: { nodes: [{ id: 'z', type: 'store', name: 'Zulu', x: 0, y: 0 }], wires: [] } }));
    renderBrowser({ currentGraph: { nodes: [{ id: 'z', type: 'store', name: 'Zulu', x: 0, y: 0 }], wires: [] } as unknown as TopologyData });
    await waitFor(() => expect(rows()).toHaveLength(2));
    const mains = document.querySelectorAll('.topology-rev-browser-row-main');
    fireEvent.click(mains[0] as HTMLElement);
    fireEvent.click(mains[1] as HTMLElement);
    await waitFor(() => expect(document.querySelector('.topology-rev-browser-detail')).not.toBeNull());

    await act(async () => {
      releaseOld?.(graph({ revision: 7, diagram: { nodes: [{ id: 'a', type: 'store', name: 'Alpha', x: 0, y: 0 }], wires: [] } }));
      await Promise.resolve();
    });

    // The newer selection still owns the pane: a late answer must never arm a
    // restore of the revision the operator already moved on from.
    await waitFor(() => expect(screen.getAllByText('Same configuration as now')).toHaveLength(1));
  });

  it('drops a stale FAILURE too, rather than painting an error over a good read', async () => {
    apiMocks.listTopologyRevisions.mockResolvedValue([summary({ revision: 7 }), summary({ revision: 9 })]);
    let rejectOld: ((e: unknown) => void) | null = null;
    apiMocks.loadTopologyRevision
      .mockImplementationOnce(() => new Promise((_resolve, reject) => { rejectOld = reject; }))
      .mockResolvedValueOnce(graph({ revision: 9 }));
    renderBrowser();
    await waitFor(() => expect(rows()).toHaveLength(2));
    const mains = document.querySelectorAll('.topology-rev-browser-row-main');
    fireEvent.click(mains[0] as HTMLElement);
    fireEvent.click(mains[1] as HTMLElement);
    await waitFor(() => expect(document.querySelector('.topology-rev-browser-detail')).not.toBeNull());

    await act(async () => { rejectOld?.(new Error('boom')); await Promise.resolve(); });

    expect(screen.queryByText('Could not load this revision')).toBeNull();
    expect(document.querySelector('.topology-rev-browser-detail')).not.toBeNull();
  });

  it('says a revision is gone rather than showing an empty graph', async () => {
    apiMocks.loadTopologyRevision.mockResolvedValue(graph({ status: 'not-found' }));
    renderBrowser();
    await waitFor(() => expect(rows()).toHaveLength(1));
    fireEvent.click(document.querySelector('.topology-rev-browser-row-main') as HTMLElement);
    await waitFor(() => expect(screen.getByText('This revision is no longer present.')).toBeInTheDocument());
  });

  it('keeps a pruned record readable and offers no preview for it', async () => {
    const deflated = graph({ status: 'deflated' });
    delete deflated.diagram;
    apiMocks.loadTopologyRevision.mockResolvedValue(deflated);
    renderBrowser();
    await waitFor(() => expect(rows()).toHaveLength(1));
    fireEvent.click(document.querySelector('.topology-rev-browser-row-main') as HTMLElement);
    await waitFor(() => expect(document.querySelector('.topology-rev-browser-pruned-detail')).not.toBeNull());
    expect(document.querySelector('.topology-rev-browser-preview')).toBeNull();
  });

  it('warns about a revision authored under an older contract', async () => {
    apiMocks.loadTopologyRevision.mockResolvedValue(graph({ contractSchemaVersion: 1 }));
    renderBrowser();
    await waitFor(() => expect(rows()).toHaveLength(1));
    fireEvent.click(document.querySelector('.topology-rev-browser-row-main') as HTMLElement);
    const note = await waitFor(() => {
      const found = document.querySelector('.topology-rev-browser-old-contract');
      expect(found).not.toBeNull();
      return found as HTMLElement;
    });
    expect(note.getAttribute('role')).toBe('note');
    expect(note.textContent).toContain('1');
  });

  it('lists the fields that changed on a node', async () => {
    apiMocks.loadTopologyRevision.mockResolvedValue(graph({
      diagram: { nodes: [{ id: 'a', type: 'store', name: 'Renamed', x: 0, y: 0 }], wires: [] },
    }));
    renderBrowser();
    await waitFor(() => expect(rows()).toHaveLength(1));
    fireEvent.click(document.querySelector('.topology-rev-browser-row-main') as HTMLElement);
    const fields = await waitFor(() => {
      const found = document.querySelector('.topology-rev-browser-change-fields');
      expect(found).not.toBeNull();
      return found as HTMLElement;
    });
    expect(fields.textContent).toContain('name');
  });

  it('previews a null graph when the revision carries no diagram', async () => {
    const onPreview = vi.fn();
    const noDiagram = graph();
    delete noDiagram.diagram;
    apiMocks.loadTopologyRevision.mockResolvedValue(noDiagram);
    renderBrowser({ onPreview });
    await waitFor(() => expect(rows()).toHaveLength(1));
    fireEvent.click(document.querySelector('.topology-rev-browser-row-main') as HTMLElement);
    await waitFor(() => expect(document.querySelector('.topology-rev-browser-preview')).not.toBeNull());
    fireEvent.click(document.querySelector('.topology-rev-browser-preview') as HTMLElement);
    expect(onPreview).toHaveBeenCalledWith(null);
  });
});

describe('TopologyRevisionBrowser — restore to draft (ADR #46 §5)', () => {
  it('offers nothing when the host wires no restore seam', async () => {
    apiMocks.loadTopologyRevision.mockResolvedValue(graph());
    renderBrowser();
    await waitFor(() => expect(rows()).toHaveLength(1));
    fireEvent.click(document.querySelector('.topology-rev-browser-row-main') as HTMLElement);
    await waitFor(() => expect(document.querySelector('.topology-rev-browser-detail')).not.toBeNull());
    expect(document.querySelector('.topology-rev-browser-restore')).toBeNull();
  });

  it('names the revision it hands to the host and disables itself while arming', async () => {
    const onRestore = vi.fn();
    apiMocks.loadTopologyRevision.mockResolvedValue(graph());
    const view = renderBrowser({ onRestore });
    await waitFor(() => expect(rows()).toHaveLength(1));
    fireEvent.click(document.querySelector('.topology-rev-browser-row-main') as HTMLElement);
    await waitFor(() => expect(document.querySelector('.topology-rev-browser-restore')).not.toBeNull());
    const button = document.querySelector('.topology-rev-browser-restore') as HTMLElement;
    expect(button).toHaveAttribute('aria-label', 'Load revision 7 onto the editor');
    fireEvent.click(button);
    expect(onRestore).toHaveBeenCalledWith(7);

    // The host drives the in-flight state through `restoringRevision`.
    view.rerender(
      <TopologyRevisionBrowser
        sessionToken={TOKEN}
        currentGraph={{ nodes: [], wires: [] } as unknown as TopologyData}
        onClose={() => {}}
        onPreview={() => {}}
        onRestore={onRestore}
        restoringRevision={7}
      />,
    );
    await waitFor(() => {
      const armed = document.querySelector('.topology-rev-browser-restore') as HTMLElement;
      expect(armed).toBeDisabled();
      expect(armed.textContent).toContain('Loading draft…');
    });
  });

  it('stays enabled while a DIFFERENT revision is being restored', async () => {
    apiMocks.loadTopologyRevision.mockResolvedValue(graph());
    renderBrowser({ onRestore: vi.fn(), restoringRevision: 8 });
    await waitFor(() => expect(rows()).toHaveLength(1));
    fireEvent.click(document.querySelector('.topology-rev-browser-row-main') as HTMLElement);
    await waitFor(() => expect(document.querySelector('.topology-rev-browser-restore')).not.toBeNull());
    expect(document.querySelector('.topology-rev-browser-restore')).toBeEnabled();
  });
});

describe('TopologyRevisionBrowser — the overlay shell', () => {
  it('swallows a press that lands on the panel so the canvas behind keeps its selection', async () => {
    const parentSpy = vi.fn();
    apiMocks.listTopologyRevisions.mockResolvedValue([summary()]);
    render(
      <div onMouseDown={parentSpy} role="presentation">
        <TopologyRevisionBrowser
          sessionToken={TOKEN}
          currentGraph={null}
          onClose={() => {}}
          onPreview={() => {}}
        />
      </div>,
    );
    await waitFor(() => expect(rows()).toHaveLength(1));
    fireEvent.mouseDown(document.querySelector('.topology-rev-browser-overlay') as HTMLElement);
    expect(parentSpy).not.toHaveBeenCalled();
  });

  it('closes through its own button', async () => {
    const onClose = vi.fn();
    renderBrowser({ onClose });
    await waitFor(() => expect(rows()).toHaveLength(1));
    fireEvent.click(screen.getByLabelText('Close deploy history'));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

describe('TopologyRevisionBrowser — failures and per-row state', () => {
  it('reports a refused revision read in the detail pane', async () => {
    apiMocks.loadTopologyRevision.mockRejectedValue(new Error('store db busy'));
    renderBrowser();
    await waitFor(() => expect(rows()).toHaveLength(1));
    fireEvent.click(document.querySelector('.topology-rev-browser-row-main') as HTMLElement);
    const alert = await waitFor(() => {
      const found = document.querySelector('.topology-rev-browser-detail.group-error, .topology-rev-browser-error');
      expect(found).not.toBeNull();
      return found as HTMLElement;
    });
    expect(alert.textContent).toContain('Could not load this revision');
    expect(alert.textContent).not.toContain('store db busy');
    expect(screen.queryByText('Loading revision…')).toBeNull();
  });

  it('marks a pruned row in the LIST so the loss is visible before selecting it', async () => {
    apiMocks.listTopologyRevisions.mockResolvedValue([
      summary({ revision: 4, restorable: false, changeNote: 'old deploy' }),
    ]);
    renderBrowser();
    await waitFor(() => expect(rows()).toHaveLength(1));
    expect(document.querySelector('.topology-rev-browser-pruned')?.textContent).toContain('Snapshot pruned — record kept');
  });

  it('pins one row without disturbing its neighbour', async () => {
    apiMocks.listTopologyRevisions.mockResolvedValue([
      summary({ revision: 9, changeNote: 'newer deploy' }),
      summary({ revision: 7, changeNote: 'older deploy' }),
    ]);
    apiMocks.pinTopologyRevision.mockResolvedValue({ status: 'updated', pinned: true, restorable: true });
    renderBrowser();
    await waitFor(() => expect(rows()).toHaveLength(2));
    const pins = document.querySelectorAll('.topology-rev-browser-pin');
    fireEvent.click(pins[1] as HTMLElement);
    await waitFor(() => {
      const after = document.querySelectorAll('.topology-rev-browser-pin');
      expect(after[1]).toHaveAttribute('aria-pressed', 'true');
      expect(after[0]).toHaveAttribute('aria-pressed', 'false');
    });
    expect(apiMocks.pinTopologyRevision).toHaveBeenCalledWith(TOKEN, 7, true, undefined);
  });

  it('counts a rerouted wire without calling it a business change', async () => {
    const wire = { id: 'w-1', from_node_id: 'a', to_node_id: 'b', direction: 'one-way' };
    apiMocks.loadTopologyRevision.mockResolvedValue(graph({
      diagram: {
        nodes: [
          { id: 'a', type: 'store', name: 'Alpha', x: 0, y: 0 },
          { id: 'b', type: 'store', name: 'Beta', x: 10, y: 0 },
        ],
        wires: [{ ...wire, bends: [{ x: 5, y: 5 }] }],
      } as unknown as TopologyData,
    }));
    renderBrowser({
      currentGraph: {
        nodes: [
          { id: 'a', type: 'store', name: 'Alpha', x: 0, y: 0 },
          { id: 'b', type: 'store', name: 'Beta', x: 10, y: 0 },
        ],
        wires: [{ ...wire, bends: [{ x: 5, y: 50 }] }],
      } as unknown as TopologyData,
    });
    await waitFor(() => expect(rows()).toHaveLength(1));
    fireEvent.click(document.querySelector('.topology-rev-browser-row-main') as HTMLElement);
    // §10: the geometry is COUNTED, never itemised — the graph is semantically
    // identical, and the moved/rerouted count says why without listing it.
    await waitFor(() => expect(screen.getByText('Same configuration as now')).toBeInTheDocument());
    expect(document.querySelector('.topology-rev-browser-geometry')?.textContent).toContain('rerouted');
  });

  it('falls back to the raw stamp when the platform cannot format it', async () => {
    const spy = vi.spyOn(Date.prototype, 'toLocaleString').mockImplementation(() => {
      throw new RangeError('bad locale');
    });
    try {
      renderBrowser();
      await waitFor(() => expect(document.querySelector('.topology-rev-browser-meta')?.textContent).toContain('2026-12-27T05:00:00.000Z'));
    } finally {
      spy.mockRestore();
    }
  });
});
});
