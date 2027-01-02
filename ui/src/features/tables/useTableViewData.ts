import { useMemo } from 'react';
import type { Table } from '@/api/tables';
import { activeTables } from './tablePoolSelection';
import { tablesForSection } from './tableVisibility';

export function useTableViewData(tables: Table[], tablePool: Table[], section: string | null, loading: boolean, error: string | null) {
  const visibleTables = useMemo(() => tablesForSection(tables, section), [tables, section]);
  const activeTableList = activeTables(tablePool, tables);
  const showEmpty = !loading && !error && visibleTables.length === 0;
  return { visibleTables, activeTableList, showEmpty };
}
