import { useEffect, type Dispatch, type SetStateAction } from 'react';
import { listen } from '@/api/tauri';
import type { Table } from '@/api/tables';

type TableStateSetter = Dispatch<SetStateAction<Table[]>>;
type SelectedTableSetter = Dispatch<SetStateAction<Table | null>>;

/** Keeps the floor plan synchronized with local and LAN table events. */
export function useTableRealtimeSync(
  loadTables: () => Promise<void>,
  setTables: TableStateSetter,
  setTablePool: TableStateSetter,
  setSelected: SelectedTableSetter,
) {
  useEffect(() => {
    let unlistenStatus: (() => void) | undefined;
    let unlistenDeleted: (() => void) | undefined;
    let unlistenTabs: (() => void) | undefined;
    let cancelled = false;

    listen('tabs:changed', () => {
      void loadTables();
    })
      .then((fn) => {
        if (cancelled) fn();
        else unlistenTabs = fn;
      })
      .catch(() => {});

    listen<Table>('tables:status-changed', (event) => {
      const updated = event.payload;
      if (!updated?.id) return;
      setTables((prev) => prev.map((table) => (table.id === updated.id ? updated : table)));
      setTablePool((prev) => prev.map((table) => (table.id === updated.id ? updated : table)));
      setSelected((current) => (current?.id === updated.id ? updated : current));
    })
      .then((fn) => {
        if (cancelled) fn();
        else unlistenStatus = fn;
      })
      .catch(() => {});

    listen<{ id: string }>('tables:deleted', (event) => {
      const { id } = event.payload;
      if (!id) return;
      setTables((prev) => prev.filter((table) => table.id !== id));
      setTablePool((prev) => prev.filter((table) => table.id !== id));
      setSelected((current) => (current?.id === id ? null : current));
    })
      .then((fn) => {
        if (cancelled) fn();
        else unlistenDeleted = fn;
      })
      .catch(() => {});

    return () => {
      cancelled = true;
      unlistenStatus?.();
      unlistenDeleted?.();
      unlistenTabs?.();
    };
  }, [loadTables, setTables, setTablePool, setSelected]);
}
