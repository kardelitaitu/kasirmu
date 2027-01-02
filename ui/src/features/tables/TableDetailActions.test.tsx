//! Quick Seat is an available-only door.
//!
//! The extracted `TableDetailActions` rendered `QuickSeatSelector`
//! unconditionally, losing the `status === 'available'` gate the
//! in-screen detail actions carry: wiring this component up would
//! offer walk-in seating on an occupied, reserved or cleaning table
//! and open a second bill on a table that already has one. Pin the
//! gate for every non-available status, and that seating still
//! dispatches from an available table.

import { describe, it, expect, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { ReactLocalization, LocalizationProvider } from '@fluent/react';
import { TableDetailActions } from './TableDetailActions';
import tablesFtl from '@/locales/tables.ftl?raw';
import type { Table } from '@/api/tables';

const bundle = new FluentBundle('en-US');
bundle.addResource(new FluentResource(tablesFtl));
const l10n = new ReactLocalization([bundle]);

function makeTable(overrides: Partial<Table> = {}): Table {
  return {
    id: 't-1',
    name: 'Table 1',
    capacity: 4,
    pos_x: 10,
    pos_y: 20,
    shape: 'circle',
    width: 8,
    height: 8,
    status: 'available',
    active_sale_id: null,
    section: 'Main',
    active: true,
    sort_order: 1,
    created_at: '',
    updated_at: '',
    ...overrides,
  };
}

function renderActions(table: Table, onQuickSeat = vi.fn()) {
  render(
    <LocalizationProvider l10n={l10n}>
      <TableDetailActions
        table={table}
        hasActiveBill={table.status === 'occupied'}
        pending={false}
        printingBill={false}
        printBillEnabled={true}
        tableTransferEnabled={true}
        showReleaseConfirm={false}
        showDeleteConfirm={false}
        hasSelectTableHandler={false}
        onSelectTable={vi.fn()}
        onSeatReservedGuests={vi.fn()}
        onActivateStatus={vi.fn()}
        onReserve={vi.fn()}
        onMarkCleaned={vi.fn()}
        onQuickSeat={onQuickSeat}
        onPrintBill={vi.fn()}
        onMoveTable={vi.fn()}
        onMergeTable={vi.fn()}
        onEditTable={vi.fn()}
        onDeleteTable={vi.fn()}
        onClose={vi.fn()}
      />
    </LocalizationProvider>,
  );
  return onQuickSeat;
}

describe('TableDetailActions quick seat gate', () => {
  it('offers quick seat on an available table and dispatches the party size', async () => {
    const onQuickSeat = renderActions(makeTable({ status: 'available' }));
    expect(screen.getByTestId('tables-quick-seat-row')).toBeInTheDocument();
    await userEvent.click(screen.getByTestId('tables-quick-seat-3'));
    expect(onQuickSeat).toHaveBeenCalledWith(3);
  });

  it.each(['occupied', 'reserved', 'cleaning'] as const)(
    'never offers quick seat on a %s table',
    (status) => {
      renderActions(makeTable({ status }));
      expect(
        screen.queryByTestId('tables-quick-seat-row'),
        `quick seat offered on a ${status} table: a second bill could open on it`,
      ).toBeNull();
      expect(screen.queryByTestId('tables-quick-seat-2')).toBeNull();
    },
  );
});
