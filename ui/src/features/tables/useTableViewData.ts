import { useMemo } from 'react';
import type { Table } from '@/api/tables';
import { activeTables } from './tablePoolSelection';
import { shouldShowEmptyTableState, tablesForSection } from './tableVisibility';

export function useTableViewData(tables: Table[], tablePool: Table[], section: string | null, loading: boolean, error: string | null) {
  const visibleTables = useMemo(() => tablesForSection(tables, section), [tables, section]);
  const activeTableList = useMemo(() => activeTables(tablePool, tables), [tablePool, tables]);
  const showEmpty = shouldShowEmptyTableState(loading, error, visibleTables.length);
  return { visibleTables, activeTableList, showEmpty };
}
