import type { ReactLocalization } from '@fluent/react';
import type { HeldCartRow } from '@/api/sales';
import type { Table } from '@/api/tables';
import type { ReservationDetails } from './tableReservationDetails';
import { TableDetailSummary } from './TableDetailSummary';
import { TabConflictWarning } from './TabConflictWarning';
import { ReleaseConfirmation } from './ReleaseConfirmation';
import { DeleteTableConfirmation } from './DeleteTableConfirmation';
import { TableActionError } from './TableActionError';
import { TableDetailActions } from './TableDetailActions';

export interface TableDetailOverlayProps {
  table: Table;
  activeBill: HeldCartRow | null | undefined;
  reservation: ReservationDetails | null;
  statusLabel: string;
  l10n: ReactLocalization;
  selectedConflict: { terminalName: string } | null;
  actionError: string | null;
  pending: boolean;
  printingBill: boolean;
  printBillEnabled: boolean | null;
  tableTransferEnabled: boolean | null;
  showReleaseConfirm: boolean;
  showDeleteConfirm: boolean;
  hasSelectTableHandler: boolean;
  onTakeover: () => void;
  onConfirmRelease: () => void;
  onCancelRelease: () => void;
  onDelete: () => void;
  onCancelDelete: () => void;
  onSelectTable: () => void;
  onSeatReservedGuests: () => void;
  onActivateStatus: () => void;
  onReserve: () => void;
  onMarkCleaned: () => void;
  onQuickSeat: (size: number) => void;
  onPrintBill: () => void;
  onMoveTable: () => void;
  onMergeTable: () => void;
  onEditTable: () => void;
  onClose: () => void;
}

/** Renders the selected table detail overlay and delegates all actions. */
export function TableDetailOverlay({ table, activeBill, reservation, statusLabel, l10n, selectedConflict, actionError, pending, printingBill, printBillEnabled, tableTransferEnabled, showReleaseConfirm, showDeleteConfirm, hasSelectTableHandler, onTakeover, onConfirmRelease, onCancelRelease, onDelete, onCancelDelete, onSelectTable, onSeatReservedGuests, onActivateStatus, onReserve, onMarkCleaned, onQuickSeat, onPrintBill, onMoveTable, onMergeTable, onEditTable, onClose }: TableDetailOverlayProps) {
  return <div className="tables-detail" role="dialog" aria-modal="true" aria-label={l10n.getString('tables-detail-label')}>
    <TableDetailSummary table={table} statusLabel={statusLabel} activeBill={activeBill ?? null} reservation={reservation} l10n={l10n} />
    {selectedConflict && <TabConflictWarning terminalName={selectedConflict.terminalName} onTakeover={onTakeover} />}
    {actionError && <TableActionError message={actionError} />}
    {showReleaseConfirm && activeBill && <ReleaseConfirmation total={{ minor_units: activeBill.total_minor, currency: activeBill.currency }} pending={pending} onConfirm={onConfirmRelease} onCancel={onCancelRelease} />}
    {showDeleteConfirm && <DeleteTableConfirmation tableName={table.name} pending={pending} onConfirm={onDelete} onCancel={onCancelDelete} />}
    <TableDetailActions table={table} hasActiveBill={Boolean(activeBill)} pending={pending} printingBill={printingBill} printBillEnabled={printBillEnabled} tableTransferEnabled={tableTransferEnabled} showReleaseConfirm={showReleaseConfirm} showDeleteConfirm={showDeleteConfirm} hasSelectTableHandler={hasSelectTableHandler} onSelectTable={onSelectTable} onSeatReservedGuests={onSeatReservedGuests} onActivateStatus={onActivateStatus} onReserve={onReserve} onMarkCleaned={onMarkCleaned} onQuickSeat={onQuickSeat} onPrintBill={onPrintBill} onMoveTable={onMoveTable} onMergeTable={onMergeTable} onEditTable={onEditTable} onDeleteTable={onDelete} onClose={onClose} />
  </div>;
}