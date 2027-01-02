import type { PointerEvent, MouseEvent, ReactNode } from 'react';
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
import { getReservationDetails, type ReservationDetails } from './tableReservationDetails';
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

interface FloorplanTableCardClassNameState {
  hasBill: boolean;
  isSlaCritical: boolean;
  isSlaWarn: boolean;
  arrangeMode: boolean;
  dragging: boolean;
  arrangeSelected: boolean;
}

function getFloorplanTableCardClassName(table: Table, shape: string, state: FloorplanTableCardClassNameState): string {
  return 'tables-table tables-table--' + table.status + ' tables-table--' + shape + (state.hasBill ? ' tables-table--has-bill' : '') + (state.isSlaCritical ? ' tables-table--sla-critical' : state.isSlaWarn ? ' tables-table--sla-warn' : '') + (state.arrangeMode ? ' tables-table--arranging' : '') + (state.dragging ? ' tables-table--dragging' : '') + (state.arrangeSelected ? ' tables-table--selected-arrange' : '');
}

function getFloorplanTableGeometry(table: Table): { shape: string; width: number; height: number } {
  return { shape: table.shape || 'circle', width: Math.max(table.width ?? 8, 2), height: Math.max(table.height ?? 8, 2) };
}

function getFloorplanTableAriaLabel(l10n: ReactLocalization, table: Table, label: string): string {
  return l10n.getString('tables-table-label', { name: table.name, status: label }) + (hasVisibleTableCapacity(table.capacity) ? ', ' + table.capacity + ' seats' : '');
}

interface FloorplanTableStatusContentProps {
  tableName: string;
  reservation: ReservationDetails | null;
  bill: HeldCartRow | undefined;
  label: string;
  elapsedMinutes: number | null;
  isSlaWarn: boolean;
  isSlaCritical: boolean;
  l10n: ReactLocalization;
}

function FloorplanTableStatusContent({ tableName, reservation, bill, label, elapsedMinutes, isSlaWarn, isSlaCritical, l10n }: FloorplanTableStatusContentProps): ReactNode {
  if (reservation) return <TableReservationBadge guestName={reservation.guestName} time={reservation.time} testId={'tables-reservation-tag-' + tableName} />;
  if (bill) return <TableBillBadge itemCount={bill.item_count} totalMinor={bill.total_minor} currency={bill.currency} elapsedMinutes={elapsedMinutes} slaWarn={isSlaWarn} slaCritical={isSlaCritical} l10n={l10n} />;
  return label;
}

export function FloorplanTableCard({ table, bill, arrangeMode, arrangeSelected, dragging, pending, l10n, onOpen, onSelectArrange, onContextMenu, onPointerDown, onPointerMove, onPointerUp, onResizePointerDown, onResizePointerMove, onResizePointerUp }: FloorplanTableCardProps) {
  const { elapsedMinutes, isSlaWarn, isSlaCritical } = getTableBillTiming(bill?.created_at);
  const reservation = table.status === 'reserved' ? getReservationDetails(bill) : null;
  const joinedTable = getJoinedTableLabel(bill);
  const { shape, width, height } = getFloorplanTableGeometry(table);
  const className = getFloorplanTableCardClassName(table, shape, { hasBill: Boolean(bill), isSlaCritical, isSlaWarn, arrangeMode, dragging, arrangeSelected });
  const label = getTableStatusLabel(l10n, table.status);
  const ariaLabel = getFloorplanTableAriaLabel(l10n, table, label);

  return <div role="listitem"><Button variant="ghost" size="sm" className={className} onClick={arrangeMode ? onSelectArrange : onOpen} onContextMenu={onContextMenu} onPointerDown={onPointerDown} onPointerMove={onPointerMove} onPointerUp={onPointerUp} onPointerCancel={onPointerUp} disabled={!arrangeMode && pending} style={{ left: table.pos_x + '%', top: table.pos_y + '%', width: width + '%', height: height + '%' }} aria-label={ariaLabel}>
    <TableCapacityBadge capacity={table.capacity} />
    <TableIdentityLabel name={table.name} />
    <TableStatusLabel><FloorplanTableStatusContent tableName={table.name} reservation={reservation} bill={bill} label={label} elapsedMinutes={elapsedMinutes} isSlaWarn={isSlaWarn} isSlaCritical={isSlaCritical} l10n={l10n} /></TableStatusLabel>
    {joinedTable && <TableJoinedBadge joinedTable={joinedTable} testId={'tables-joined-tag-' + table.name} />}
    {arrangeSelected && <TableResizeHandle tableName={table.name} onPointerDown={onResizePointerDown} onPointerMove={onResizePointerMove} onPointerUp={onResizePointerUp} />}
  </Button></div>;
}
