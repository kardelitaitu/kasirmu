import type { PointerEvent, MouseEvent } from 'react';
import type { ReactLocalization } from '@fluent/react';
import { Button } from '@/components/Button';
import type { Table } from '@/api/tables';
import type { HeldCartRow } from '@/api/sales';
import { TableCapacityBadge } from './TableCapacityBadge';
import { TableIdentityLabel } from './TableIdentityLabel';
import { TableStatusLabel } from './TableStatusLabel';
import { TableReservationBadge } from './TableReservationBadge';
import { TableJoinedBadge } from './TableJoinedBadge';
import { TableBillBadge } from './TableBillBadge';
import { TableResizeHandle } from './TableResizeHandle';
import { getTableBillTiming } from './tableBillTiming';
import { getReservationDetails } from './tableReservationDetails';
import { getJoinedTableLabel } from './tableJoinedLabel';
import { getTableStatusLabel } from './resolveTableStatusLabel';
import { hasVisibleTableCapacity } from './tableCapacity';

interface FloorplanTableCardProps {
  table: Table;
  bill: HeldCartRow | undefined;
  arrangeMode: boolean;
  arrangeSelected: boolean;
  dragging: boolean;
  pending: boolean;
  l10n: ReactLocalization;
  onOpen: () => void;
  onSelectArrange: () => void;
  onContextMenu: (event: MouseEvent<HTMLButtonElement>) => void;
  onPointerDown: (event: PointerEvent<HTMLButtonElement>) => void;
  onPointerMove: (event: PointerEvent<HTMLButtonElement>) => void;
  onPointerUp: (event: PointerEvent<HTMLButtonElement>) => void;
  onResizePointerDown: (event: PointerEvent<HTMLSpanElement>) => void;
  onResizePointerMove: (event: PointerEvent<HTMLSpanElement>) => void;
  onResizePointerUp: (event: PointerEvent<HTMLSpanElement>) => void;
}

export function FloorplanTableCard({ table, bill, arrangeMode, arrangeSelected, dragging, pending, l10n, onOpen, onSelectArrange, onContextMenu, onPointerDown, onPointerMove, onPointerUp, onResizePointerDown, onResizePointerMove, onResizePointerUp }: FloorplanTableCardProps) {
  const { elapsedMinutes, isSlaWarn, isSlaCritical } = getTableBillTiming(bill?.created_at);
  const reservation = table.status === 'reserved' ? getReservationDetails(bill) : null;
  const joinedTable = getJoinedTableLabel(bill);
  const shape = table.shape || 'circle';
  const width = Math.max(table.width ?? 8, 2);
  const height = Math.max(table.height ?? 8, 2);
  const className = 'tables-table tables-table--' + table.status + ' tables-table--' + shape + (bill ? ' tables-table--has-bill' : '') + (isSlaCritical ? ' tables-table--sla-critical' : isSlaWarn ? ' tables-table--sla-warn' : '') + (arrangeMode ? ' tables-table--arranging' : '') + (dragging ? ' tables-table--dragging' : '') + (arrangeSelected ? ' tables-table--selected-arrange' : '');
  const label = getTableStatusLabel(l10n, table.status);
  const ariaLabel = l10n.getString('tables-table-label', { name: table.name, status: label }) + (hasVisibleTableCapacity(table.capacity) ? ', ' + table.capacity + ' seats' : '');

  return <div role="listitem"><Button variant="ghost" size="sm" className={className} onClick={arrangeMode ? onSelectArrange : onOpen} onContextMenu={onContextMenu} onPointerDown={onPointerDown} onPointerMove={onPointerMove} onPointerUp={onPointerUp} onPointerCancel={onPointerUp} disabled={!arrangeMode && pending} style={{ left: table.pos_x + '%', top: table.pos_y + '%', width: width + '%', height: height + '%' }} aria-label={ariaLabel}>
    <TableCapacityBadge capacity={table.capacity} />
    <TableIdentityLabel name={table.name} />
    <TableStatusLabel>{reservation ? <TableReservationBadge guestName={reservation.guestName} time={reservation.time} testId={'tables-reservation-tag-' + table.name} /> : bill ? <TableBillBadge itemCount={bill.item_count} totalMinor={bill.total_minor} currency={bill.currency} elapsedMinutes={elapsedMinutes} slaWarn={isSlaWarn} slaCritical={isSlaCritical} l10n={l10n} /> : label}</TableStatusLabel>
    {joinedTable && <TableJoinedBadge joinedTable={joinedTable} testId={'tables-joined-tag-' + table.name} />}
    {arrangeSelected && <TableResizeHandle tableName={table.name} onPointerDown={onResizePointerDown} onPointerMove={onResizePointerMove} onPointerUp={onResizePointerUp} />}
  </Button></div>;
}
