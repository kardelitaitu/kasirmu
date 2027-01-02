import { useCallback } from 'react';
import type { Table } from '@/api/tables';
import type { TableModalState } from './tableModalState';

interface TableEditorModalOptions {
  section: string | null;
  sections: string[];
  setTableModal: (state: TableModalState | null) => void;
  setTableModalError: (error: string | null) => void;
}

export function useTableEditorModal({ section, sections, setTableModal, setTableModalError }: TableEditorModalOptions) {
  const openAddTableModal = useCallback(() => {
    setTableModal({ name: '', capacity: 4, section: section || (sections[0] ?? 'Main'), shape: 'circle' });
    setTableModalError(null);
  }, [section, sections, setTableModal, setTableModalError]);

  const openEditTableModal = useCallback((table: Table) => {
    setTableModal({
      id: table.id,
      name: table.name,
      capacity: table.capacity,
      section: table.section || 'Main',
      shape: table.shape || 'circle',
    });
    setTableModalError(null);
  }, [setTableModal, setTableModalError]);

  return { openAddTableModal, openEditTableModal };
}
