import { useCallback, type MutableRefObject } from 'react';
import type { Table } from '@/api/tables';

interface DetailPanelOptions {
  setSelected: (table: Table | null) => void;
  setActionError: (error: string | null) => void;
  setShowReleaseConfirm: (visible: boolean) => void;
  setShowDeleteConfirm: (visible: boolean) => void;
  triggerRef: MutableRefObject<HTMLElement | null>;
}

export function useTableDetailPanel({
  setSelected,
  setActionError,
  setShowReleaseConfirm,
  setShowDeleteConfirm,
  triggerRef,
}: DetailPanelOptions) {
  const openDetail = useCallback((table: Table) => {
    triggerRef.current = document.activeElement as HTMLElement | null;
    setActionError(null);
    setShowReleaseConfirm(false);
    setShowDeleteConfirm(false);
    setSelected(table);
  }, [setActionError, setSelected, setShowDeleteConfirm, setShowReleaseConfirm, triggerRef]);

  const closeDetail = useCallback(() => {
    setSelected(null);
    setActionError(null);
    setShowReleaseConfirm(false);
    setShowDeleteConfirm(false);
    triggerRef.current?.focus();
  }, [setActionError, setSelected, setShowDeleteConfirm, setShowReleaseConfirm, triggerRef]);

  return { openDetail, closeDetail };
}
