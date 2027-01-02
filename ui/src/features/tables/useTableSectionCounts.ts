import { useCallback, useMemo } from 'react';
import type { Table } from '@/api/tables';
import { aggregateTables } from './tableAggregation';

export function useTableSectionCounts(tables: Table[]) {
  const aggregates = useMemo(() => aggregateTables(tables), [tables]);
  const getSectionCounts = useCallback(
    (sectionName: string) => aggregates.sectionCounts.get(sectionName) ?? { total: 0, occupied: 0 },
    [aggregates.sectionCounts],
  );
  return { ...aggregates, getSectionCounts };
}
