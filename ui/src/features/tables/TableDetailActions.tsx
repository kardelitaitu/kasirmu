import type { Table } from '@/api/tables';
import { AssignTableToOrderAction } from './AssignTableToOrderAction';
import { SeatReservedGuestsAction } from './SeatReservedGuestsAction';
import { TableStatusAction } from './TableStatusAction';
import { ReserveTableAction } from './ReserveTableAction';
import { MarkTableCleanedAction } from './MarkTableCleanedAction';
import { QuickSeatSelector } from './QuickSeatSelector';
import { PrintTableBillAction } from './PrintTableBillAction';
import { TableTransferActions } from './TableTransferActions';
import { TableEditDeleteActions } from './TableEditDeleteActions';
import { CloseTableDetailAction } from './CloseTableDetailAction';
import { canDeleteTable } from './tableStatusMutation';

interface TableDetailActionsProps {
  table: Table;
  hasActiveBill: boolean;
  pending: boolean;
  printingBill: boolean;
  printBillEnabled: boolean | null;
  tableTransferEnabled: boolean | null;
  showReleaseConfirm: boolean;
  showDeleteConfirm: boolean;
  hasSelectTableHandler: boolean;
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
  onDeleteTable: () => void;
  onClose: () => void;
}

export function TableDetailActions({ table, hasActiveBill, pending, printingBill, printBillEnabled, tableTransferEnabled, showReleaseConfirm, showDeleteConfirm, hasSelectTableHandler, onSelectTable, onSeatReservedGuests, onActivateStatus, onReserve, onMarkCleaned, onQuickSeat, onPrintBill, onMoveTable, onMergeTable, onEditTable, onDeleteTable, onClose }: TableDetailActionsProps) {
  return <div className="tables-detail-actions">
    {hasSelectTableHandler && <AssignTableToOrderAction hasActiveBill={hasActiveBill} onSelect={onSelectTable} />}
    {!showReleaseConfirm && !showDeleteConfirm && <>
      {table.status === 'reserved' && <SeatReservedGuestsAction pending={pending} onSeat={onSeatReservedGuests} />}
      <TableStatusAction status={table.status} pending={pending} onActivate={onActivateStatus} />
      {table.status === 'available' && <ReserveTableAction onOpen={onReserve} />}
      {table.status === 'cleaning' && <MarkTableCleanedAction pending={pending} onMarkCleaned={onMarkCleaned} />}
      {table.status === 'available' && <QuickSeatSelector pending={pending} onSeat={onQuickSeat} />}
      {hasActiveBill && printBillEnabled !== false && <PrintTableBillAction printing={printingBill} onPrint={onPrintBill} />}
      {hasActiveBill && tableTransferEnabled !== false && <TableTransferActions onMove={onMoveTable} onMerge={onMergeTable} />}
      <TableEditDeleteActions canDelete={canDeleteTable(hasActiveBill, table.status)} onEdit={onEditTable} onDelete={onDeleteTable} />
    </>}
    <CloseTableDetailAction onClose={onClose} />
  </div>;
}
