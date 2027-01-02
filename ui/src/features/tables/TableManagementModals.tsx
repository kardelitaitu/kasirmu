import type { FormEvent } from 'react';
import type { ReactLocalization } from '@fluent/react';
import type { HeldCartRow } from '@/api/sales';
import type { Table } from '@/api/tables';
import type { TableModalState, TableReservationModalState } from './tableModalState';
import { TableEditorModal } from './TableEditorModal';
import { MoveTableModal } from './MoveTableModal';
import { MergeTableModal } from './MergeTableModal';
import { ReservationModal } from './ReservationModal';
import { SectionDeleteConfirmation } from './SectionDeleteConfirmation';

export interface TableManagementModalsProps {
  tableModal: TableModalState | null;
  sections: string[];
  tableModalSaving: boolean;
  tableModalError: string | null;
  reserveModal: TableReservationModalState | null;
  reservingTable: boolean;
  moveTableModal: Table | null;
  mergeTableModal: Table | null;
  activeTableList: Table[];
  selectedDestTableId: string;
  selectedMergeDestTableId: string;
  movingTable: boolean;
  mergingTable: boolean;
  pendingSectionDelete: string | null;
  deletingSection: boolean;
  getTableBill: (tableName: string) => HeldCartRow | undefined;
  l10n: ReactLocalization;
  onTableModalClose: () => void;
  onTableModalSubmit: (event: FormEvent) => void;
  onTableModalChange: (state: TableModalState) => void;
  onMoveSelect: (id: string) => void;
  onMoveConfirm: () => void;
  onMoveClose: () => void;
  onMergeSelect: (id: string) => void;
  onMergeConfirm: () => void;
  onMergeClose: () => void;
  onReservationChange: (state: TableReservationModalState) => void;
  onReservationSubmit: (event: FormEvent) => void;
  onReservationClose: () => void;
  onSectionDeleteCancel: () => void;
  onSectionDeleteConfirm: () => void;
}

/** Renders the table screen's modal stack while keeping orchestration in the screen. */
export function TableManagementModals({ tableModal, sections, tableModalSaving, tableModalError, reserveModal, reservingTable, moveTableModal, mergeTableModal, activeTableList, selectedDestTableId, selectedMergeDestTableId, movingTable, mergingTable, pendingSectionDelete, deletingSection, getTableBill, l10n, onTableModalClose, onTableModalSubmit, onTableModalChange, onMoveSelect, onMoveConfirm, onMoveClose, onMergeSelect, onMergeConfirm, onMergeClose, onReservationChange, onReservationSubmit, onReservationClose, onSectionDeleteCancel, onSectionDeleteConfirm }: TableManagementModalsProps) {
  return <>
    {tableModal && <TableEditorModal tableModal={tableModal} sections={sections} tableModalSaving={tableModalSaving} tableModalError={tableModalError} l10n={l10n} onClose={onTableModalClose} onSubmit={onTableModalSubmit} onChange={onTableModalChange} />}
    {moveTableModal && <MoveTableModal source={moveTableModal} tables={activeTableList} selectedId={selectedDestTableId} moving={movingTable} l10n={l10n} onSelect={onMoveSelect} onConfirm={onMoveConfirm} onClose={onMoveClose} />}
    {mergeTableModal && <MergeTableModal source={mergeTableModal} tables={activeTableList} getBill={getTableBill} selectedId={selectedMergeDestTableId} merging={mergingTable} l10n={l10n} onSelect={onMergeSelect} onConfirm={onMergeConfirm} onClose={onMergeClose} />}
    {reserveModal && <ReservationModal reservation={reserveModal} reserving={reservingTable} l10n={l10n} onChange={(next) => onReservationChange({ ...next, phone: next.phone ?? "", partySize: typeof next.partySize === "number" ? next.partySize : 1, time: next.time ?? "", notes: next.notes ?? "" })} onSubmit={onReservationSubmit} onClose={onReservationClose} />}
    <SectionDeleteConfirmation sectionName={pendingSectionDelete} deleting={deletingSection} l10n={l10n} onCancel={onSectionDeleteCancel} onConfirm={onSectionDeleteConfirm} />
  </>;
}
