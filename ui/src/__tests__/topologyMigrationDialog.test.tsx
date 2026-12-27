import { describe, expect, it, vi } from 'vitest';
import { useState } from 'react';
import type { ReactNode } from 'react';
import { fireEvent, render, screen, within } from '@testing-library/react';
import {
  TopologyMigrationDialog,
  type TopologyMigrationDialogProps,
} from '@/features/locations/topologyMigrationDialog';

// ── The legacy-wire migration dialog, mounted directly ───────────────────
//
// The editor suites reach this dialog's markup (the composition-C1 extraction
// kept every testid byte-identical) but none of them ever presses it: the
// select's onChange and the container's mousedown stopper are the two
// behaviours the extraction MOVED, and both were dark. The dialog owns no
// state and no hooks, so mounting it here cannot disturb the editor's hook
// order — that is exactly why it is safe to drive in isolation.

vi.mock('@fluent/react', () => ({
  Localized: ({ children }: { children?: ReactNode }) => <>{children}</>,
  useLocalization: () => ({ l10n: { getString: (id: string) => id } }),
}));

type Props = TopologyMigrationDialogProps;

const ENTRIES = [
  {
    wire: { id: 'w1' },
    from: { id: 'n1', name: 'Kitchen' },
    to: { id: 'n2', name: 'Bar' },
    options: [{ fromPortId: 'p1', toPortId: 'p2', labelId: 'topology-wire-label-connected' }],
  },
] as unknown as Props['entries'];

const DELETE_ONLY = [
  { wire: { id: 'w2' }, from: { id: 'n3', name: 'Patio' }, to: { id: 'n4', name: 'Terrace' }, options: [] },
] as unknown as Props['entries'];

const outerMouseDown = vi.fn();

function Harness({
  entries,
  onLater,
  onResolve,
}: {
  entries: Props['entries'];
  onLater: () => void;
  onResolve: () => void;
}) {
  const [selections, setSelections] = useState<Record<string, number | 'delete'>>({});
  return (
    <div role="presentation" onMouseDown={outerMouseDown}>
      <TopologyMigrationDialog
        entries={entries}
        selectionFor={(id, optionsLen) => selections[id] ?? (optionsLen > 0 ? 0 : 'delete')}
        setMigrationSelections={setSelections}
        onLater={onLater}
        onResolve={onResolve}
        l10n={{
          getString: ((id: string, args?: Record<string, unknown>) =>
            args ? id + '|' + String(args['from']) + '->' + String(args['to']) : id) as unknown as Props['l10n']['getString'],
        }}
      />
    </div>
  );
}

function mount(entries: Props['entries'] = ENTRIES) {
  const onLater = vi.fn();
  const onResolve = vi.fn();
  outerMouseDown.mockClear();
  const view = render(<Harness entries={entries} onLater={onLater} onResolve={onResolve} />);
  return { ...view, onLater, onResolve };
}

describe('TopologyMigrationDialog — the choices it writes and the press it swallows', () => {
  it('names both endpoints and offers every legal meaning plus delete', () => {
    mount();
    expect(screen.getByText('Kitchen → Bar')).toBeTruthy();

    const select = screen.getByRole('combobox');
    expect(select.getAttribute('aria-label')).toBe('topology-migration-select-aria|Kitchen->Bar');
    // selectionFor's fallback: the first legal option when one exists.
    expect((select as HTMLSelectElement).value).toBe('0');
    expect(within(select).getByRole('option', { name: 'topology-wire-label-connected' })).toBeTruthy();
    expect(within(select).getByRole('option', { name: 'topology-migration-delete' })).toBeTruthy();
    // The dialog is labelled by its own title, not by a caller-supplied id.
    expect(screen.getByRole('dialog').getAttribute('aria-labelledby')).toBe('topology-migration-title');
  });

  it('writes "delete" as the literal and every other choice as a number', () => {
    mount();
    const select = screen.getByRole('combobox') as HTMLSelectElement;

    fireEvent.change(select, { target: { value: 'delete' } });
    expect(select.value).toBe('delete');

    fireEvent.change(select, { target: { value: '0' } });
    expect(select.value).toBe('0');
  });

  it('swallows a mousedown so the canvas underneath does not start a marquee', () => {
    mount();
    fireEvent.mouseDown(screen.getByRole('dialog'));
    expect(outerMouseDown).not.toHaveBeenCalled();

    // CONTROL: a press outside the dialog still reaches the wrapper.
    fireEvent.mouseDown(screen.getByRole('dialog').parentElement as HTMLElement);
    expect(outerMouseDown).toHaveBeenCalledTimes(1);
  });

  it('hands Later and Resolve to the migration hook', () => {
    const { onLater, onResolve } = mount();
    fireEvent.click(screen.getByText('Later'));
    expect(onLater).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByText('Resolve'));
    expect(onResolve).toHaveBeenCalledTimes(1);
  });

  it('shows delete-only for a wire with no compatible meaning', () => {
    mount(DELETE_ONLY);
    const select = screen.getByRole('combobox') as HTMLSelectElement;
    expect(select.value).toBe('delete');
    expect(within(select).getAllByRole('option')).toHaveLength(1);
  });
});
