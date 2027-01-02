import { useCallback } from 'react';
import type { Table } from '@/api/tables';
import { availableMoveDestinations, mergeDestinations } from './tableTransferCandidates';

interface TransferModalOptions {
  activeTables: Table[];
  getTableBill: (tableName: string) => unknown;
  setSelectedDestTableId: (id: string) => void;
  setMoveTableModal: (table: Table | null) => void;
  setSelectedMergeDestTableId: (id: string) => void;
  setMergeTableModal: (table: Table | null) => void;
}

export function useTableTransferModals({
  activeTables,
  getTableBill,
  setSelectedDestTableId,
  setMoveTableModal,
  setSelectedMergeDestTableId,
  setMergeTableModal,
}: TransferModalOptions) {
  const openMoveTable = useCallback((table: Table) => {
    const available = availableMoveDestinations(activeTables, table.id);
    setSelectedDestTableId(available[0]?.id ?? '');
    setMoveTableModal(table);
  }, [activeTables, setMoveTableModal, setSelectedDestTableId]);

  const openMergeTable = useCallback((table: Table) => {
    const candidates = mergeDestinations(activeTables, table.id, (tableName) => Boolean(getTableBill(tableName)));
    setSelectedMergeDestTableId(candidates[0]?.id ?? '');
    setMergeTableModal(table);
  }, [activeTables, getTableBill, setMergeTableModal, setSelectedMergeDestTableId]);

  return { openMoveTable, openMergeTable };
}
