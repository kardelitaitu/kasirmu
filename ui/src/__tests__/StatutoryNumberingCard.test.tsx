/**
 * @file StatutoryNumberingCard.test.tsx
 * @description The numbering card's contract, in the order it can be got wrong:
 * the form must be SEEDED from the (entity, kind) read (a blank form would
 * overwrite a live series), the read must FOLLOW a pair change (one card shows
 * many series), the save must submit the whole args record and then RE-READ
 * (the write returns nothing, so only the row proves the counter survived), and
 * the counter itself must never be an input — a reconfiguration may not look
 * like it can reset a statutory series.
 */
import { describe, expect, it, beforeEach, vi } from 'vitest';
import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { renderWithProvidersSync } from '@/__tests__/test-utils/render';
import { StatutoryNumberingCard } from '@/features/settings/screens/StatutoryNumberingCard';
import settingsFtl from '@/locales/settings.ftl?raw';

const mocks = vi.hoisted(() => ({
  listEntities: vi.fn(),
  getSeq: vi.fn(),
  upsert: vi.fn(),
  listAll: vi.fn(),
}));

vi.mock('@/api/legalEntities', () => ({
  listLegalEntitiesScoped: (...args: unknown[]) => mocks.listEntities(...args),
}));
vi.mock('@/api/fiscal', () => ({
  getDocumentNumberSequenceScoped: (...args: unknown[]) => mocks.getSeq(...args),
  upsertDocumentNumberSequenceScoped: (...args: unknown[]) => mocks.upsert(...args),
  listDocumentNumberSequencesScoped: (...args: unknown[]) => mocks.listAll(...args),
}));
// REACTIVE session: a card mounted on a terminal that has not signed in yet must
// read nothing. The token lives in a store so one case can mount without one.
const wsState = vi.hoisted(() => ({ token: 'tok-1' as string, subs: new Set<() => void>() }));
vi.mock('@/contexts/WorkspaceContext', async () => {
  const { useSyncExternalStore } = await import('react');
  return {
    useWorkspace: () => ({
      sessionToken: useSyncExternalStore(
        (cb: () => void) => {
          wsState.subs.add(cb);
          return () => { wsState.subs.delete(cb); };
        },
        () => wsState.token,
      ),
    }),
  };
});

/** A configured series, mid-run: 41 numbers already issued. */
const SERIES = {
  id: 'seq-1',
  legalEntityId: 'ent-1',
  documentKind: 'receipt',
  prefix: 'NO.',
  currentValue: 41,
  resetPeriod: 'monthly',
  padding: 5,
  periodKey: '2026-09',
  createdAt: '2026-09-01T00:00:00.000Z',
  updatedAt: '2026-09-01T00:00:00.000Z',
};

const ENTITIES = [
  {
    id: 'ent-1',
    tenantId: 'default',
    name: 'PT Utama',
    legalName: 'PT Utama',
    registrationNumber: '',
    taxId: '',
    status: 'active' as const,
    createdAt: '2026-09-01T00:00:00.000Z',
    updatedAt: '2026-09-01T00:00:00.000Z',
  },
];

function setSessionToken(token: string) {
  wsState.token = token;
  for (const cb of wsState.subs) cb();
}

function renderCard() {
  return renderWithProvidersSync(<StatutoryNumberingCard />, settingsFtl);
}

beforeEach(() => {
  mocks.listEntities.mockReset().mockResolvedValue(ENTITIES);
  mocks.getSeq.mockReset().mockResolvedValue(SERIES);
  mocks.upsert.mockReset().mockResolvedValue(undefined);
  mocks.listAll.mockReset().mockResolvedValue([SERIES]);
});

describe('StatutoryNumberingCard', () => {
  it('seeds every field from the pair read', async () => {
    renderCard();
    await waitFor(() => {
      expect(screen.getByLabelText('Prefix')).toHaveValue('NO.');
    });
    expect(screen.getByLabelText('Zero padding')).toHaveValue(5);
    expect(screen.getByLabelText('Resets')).toHaveValue('monthly');
    expect(screen.getByText(/Last number issued: 41/)).toBeInTheDocument();
    expect(mocks.getSeq).toHaveBeenCalledWith('tok-1', 'ent-1', 'receipt');
  });

  it('shows the counter as context and never as an input', async () => {
    renderCard();
    await waitFor(() => {
      expect(screen.getByText(/Last number issued: 41/)).toBeInTheDocument();
    });
    expect(screen.queryByLabelText(/current number|counter|Last number/i)).toBeNull();
    expect(
      screen.getByText('Changing prefix, padding or period never resets this counter.'),
    ).toBeInTheDocument();
  });

  it('offers inert defaults for an unconfigured pair', async () => {
    mocks.getSeq.mockResolvedValue(null);
    renderCard();
    await waitFor(() => {
      expect(screen.getByText('This pair has no series yet — saving creates one from zero.'));
    });
    expect(screen.getByLabelText('Prefix')).toHaveValue('');
    expect(screen.getByLabelText('Zero padding')).toHaveValue(0);
    expect(screen.getByLabelText('Resets')).toHaveValue('never');
  });

  it('reads the pair it was switched to', async () => {
    renderCard();
    await waitFor(() => {
      expect(mocks.getSeq).toHaveBeenCalledWith('tok-1', 'ent-1', 'receipt');
    });
    fireEvent.change(screen.getByLabelText('Document kind'), { target: { value: 'invoice' } });
    await waitFor(() => {
      expect(mocks.getSeq).toHaveBeenCalledWith('tok-1', 'ent-1', 'invoice');
    });
  });

  it('submits the whole args record, then re-reads the row it wrote', async () => {
    renderCard();
    await waitFor(() => {
      expect(screen.getByLabelText('Prefix')).toHaveValue('NO.');
    });
    fireEvent.change(screen.getByLabelText('Prefix'), { target: { value: 'FB' } });
    fireEvent.change(screen.getByLabelText('Zero padding'), { target: { value: '3' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save series' }));
    await waitFor(() => {
      expect(mocks.upsert).toHaveBeenCalledWith(
        'tok-1',
        expect.objectContaining({ legalEntityId: 'ent-1', documentKind: 'receipt' }),
      );
    });
    expect(mocks.upsert.mock.calls[0]?.[1]).toEqual({
      legalEntityId: 'ent-1',
      documentKind: 'receipt',
      prefix: 'FB',
      resetPeriod: 'monthly',
      padding: 3,
    });
    // Re-read proves the counter survived the write; the card does not patch
    // its own copy of it.
    await waitFor(() => {
      expect(mocks.getSeq).toHaveBeenLastCalledWith('tok-1', 'ent-1', 'receipt');
    });
    expect(screen.getByText('Series saved')).toBeInTheDocument();
  });

  it('writes once when Save series is double-tapped', async () => {
    // The upsert is a same-key ON CONFLICT write, so a replay cannot corrupt the series.
    // What it can do: share one \`saveError\` / \`saved\` pair AND race the counter re-read
    // that follows each write, so the operator is shown the value from the tap that lost.
    renderCard();
    await waitFor(() => {
      expect(screen.getByLabelText('Prefix')).toHaveValue('NO.');
    });

    const saveBtn = screen.getByRole('button', { name: 'Save series' });
    await act(async () => {
      fireEvent.click(saveBtn);
      fireEvent.click(saveBtn);
    });

    await waitFor(() => expect(mocks.upsert).toHaveBeenCalledTimes(1));
  });

  it('reports a failed save without pretending it worked', async () => {
    mocks.upsert.mockRejectedValue(new Error('nope'));
    renderCard();
    await waitFor(() => {
      expect(screen.getByLabelText('Prefix')).toHaveValue('NO.');
    });
    fireEvent.click(screen.getByRole('button', { name: 'Save series' }));
    await waitFor(() => {
      expect(screen.getByRole('alert')).toBeInTheDocument();
    });
    expect(screen.queryByText('Series saved')).toBeNull();
  });

  // ── W5-C: the series overview (the card finally SHOWS what exists) ──

  it('lists every configured series with its live counter', async () => {
    const invoice = {
      ...SERIES,
      id: 'seq-2',
      documentKind: 'invoice',
      prefix: 'F/',
      currentValue: 7,
    };
    mocks.listAll.mockResolvedValue([SERIES, invoice]);
    renderCard();
    await waitFor(() => {
      expect(screen.getByRole('table')).toBeInTheDocument();
    });
    // Entity name resolved from the loaded entity list, not the raw id
    // (at least once per table row; the entity <select> adds one more).
    expect(screen.getAllByText('PT Utama').length).toBeGreaterThanOrEqual(2);
    expect(screen.getByText('NO.')).toBeInTheDocument();
    expect(screen.getByText('F/')).toBeInTheDocument();
    expect(screen.getAllByText('Invoice').length).toBeGreaterThan(0);
    expect(screen.getByText('7')).toBeInTheDocument();
    // The counter column shows the LIVE value, exactly what the next
    // statutory number continues from.
    expect(screen.getByText('41')).toBeInTheDocument();
  });

  it('shows the overview empty state when no series exists yet', async () => {
    mocks.listAll.mockResolvedValue([]);
    renderCard();
    await waitFor(() => {
      expect(
        screen.getByText('No series configured yet — save one above to see it here.'),
      ).toBeInTheDocument();
    });
    expect(screen.queryByRole('table')).toBeNull();
  });

  it('reads nothing without a session', async () => {
    setSessionToken('');
    try {
      renderCard();
      await act(async () => { await Promise.resolve(); });
      expect(mocks.listEntities).not.toHaveBeenCalled();
      expect(mocks.getSeq).not.toHaveBeenCalled();
      // The effect returns before clearing `loading`, so the card keeps its
      // loading state rather than claiming there is nothing to number.
      expect(screen.getByText('Loading…')).toBeInTheDocument();
    } finally {
      setSessionToken('tok-1');
    }
  });

  it('reports a failed entity read instead of rendering an empty card', async () => {
    mocks.listEntities.mockRejectedValue(new Error('db is locked'));
    renderCard();
    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent('Could not read the number series.');
    });
    // ERR-05: the backend text never reaches the operator.
    expect(screen.queryByText(/db is locked/)).toBeNull();
  });

  it('shows the no-entity state when the org has no legal entity yet', async () => {
    mocks.listEntities.mockResolvedValue([]);
    renderCard();
    await waitFor(() => {
      expect(
        screen.getByText('No legal entity to number documents for yet.'),
      ).toBeInTheDocument();
    });
    expect(mocks.getSeq).not.toHaveBeenCalled();
  });

  it('reads the series of the entity it is switched to', async () => {
    const second = {
      ...ENTITIES[0]!,
      id: 'ent-2',
      name: 'PT Cabang',
      legalName: 'PT Cabang',
    };
    mocks.listEntities.mockResolvedValue([...ENTITIES, second]);
    renderCard();
    await waitFor(() => {
      expect(mocks.getSeq).toHaveBeenCalledWith('tok-1', 'ent-1', 'receipt');
    });

    fireEvent.change(screen.getByLabelText('Legal entity'), { target: { value: 'ent-2' } });
    await waitFor(() => {
      expect(mocks.getSeq).toHaveBeenCalledWith('tok-1', 'ent-2', 'receipt');
    });
  });

  it('saves the reset period the operator picked', async () => {
    renderCard();
    await waitFor(() => {
      expect(screen.getByLabelText('Prefix')).toHaveValue('NO.');
    });
    fireEvent.change(screen.getByLabelText('Resets'), { target: { value: 'yearly' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save series' }));
    await waitFor(() => {
      expect(mocks.upsert).toHaveBeenCalledWith(
        'tok-1',
        expect.objectContaining({ legalEntityId: 'ent-1', resetPeriod: 'yearly' }),
      );
    });
  });

  it('drops an entity answer that lands after the card unmounted', async () => {
    let release!: (v: unknown) => void;
    mocks.listEntities.mockReturnValue(new Promise((r) => { release = r; }));
    const view = renderCard();
    await act(async () => { await Promise.resolve(); });
    view.unmount();
    await act(async () => {
      release(ENTITIES);
      await Promise.resolve();
    });
    // The cancelled guard stops the unmounted card from issuing the series read.
    expect(mocks.getSeq).not.toHaveBeenCalled();
    expect(mocks.listAll).not.toHaveBeenCalled();
  });

  it('reports a failed pair read instead of leaving the form seeded from the last entity', async () => {
    mocks.getSeq.mockRejectedValue(new Error('ipc down'));
    renderCard();
    await waitFor(() => {
      expect(screen.getByRole('alert')).toHaveTextContent('Could not read the number series.');
    });
  });

  it('refuses to save once the session is gone, and writes nothing', async () => {
    renderCard();
    await waitFor(() => {
      expect(screen.getByLabelText('Prefix')).toHaveValue('NO.');
    });

    setSessionToken('');
    try {
      // Flush the re-render first: the click handler is rebuilt with the NEW token,
      // which is what the guard reads.
      await act(async () => { await Promise.resolve(); });
      const save = screen.getByRole('button', { name: 'Save series' });
      fireEvent.click(save);
      await act(async () => { await Promise.resolve(); });
      expect(mocks.upsert).not.toHaveBeenCalled();
    } finally {
      setSessionToken('tok-1');
    }
  });
});
