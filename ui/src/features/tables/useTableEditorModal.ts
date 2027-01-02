import { useCallback } from 'react';
import type { Table } from '@/api/tables';
import { createTableModalState, editTableModalState, type TableModalState } from './tableModalState';

interface TableEditorModalOptions {
  section: string | null;
  sections: string[];
  setTableModal: (state: TableModalState | null) => void;
  setTableModalError: (error: string | null) => void;
}

export function useTableEditorModal({ section, sections, setTableModal, setTableModalError }: TableEditorModalOptions) {
  const openAddTableModal = useCallback(() => {
    setTableModal(createTableModalState(section, sections));
    setTableModalError(null);
  }, [section, sections, setTableModal, setTableModalError]);

  const openEditTableModal = useCallback((table: Table) => {
    setTableModal(editTableModalState(table));
    setTableModalError(null);
  }, [setTableModal, setTableModalError]);

  return { openAddTableModal, openEditTableModal };
}
