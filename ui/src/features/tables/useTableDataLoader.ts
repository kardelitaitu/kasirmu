import { useCallback, useRef, type Dispatch, type SetStateAction } from 'react';
import { listOpenBillsScoped, type HeldCartRow } from '@/api/sales';
import { listTablesScoped, type Table } from '@/api/tables';
import { l10nErrorMessage } from '@/utils/app-error';
import { asArray } from '@/utils/ipc-payload';

interface UseTableDataLoaderOptions {
  sessionToken: string;
  section: string | null;
  l10n: Parameters<typeof l10nErrorMessage>[1];
  setTables: Dispatch<SetStateAction<Table[]>>;
  setTablePool: Dispatch<SetStateAction<Table[]>>;
  setOpenBills: Dispatch<SetStateAction<HeldCartRow[]>>;
  setBillsUnknown: Dispatch<SetStateAction<boolean>>;
  setLoading: Dispatch<SetStateAction<boolean>>;
  setError: Dispatch<SetStateAction<string | null>>;
}

/** Loads the active floor plan and its open bills with stale-response protection. */
export function useTableDataLoader({
  sessionToken,
  section,
  l10n,
  setTables,
  setTablePool,
  setOpenBills,
  setBillsUnknown,
  setLoading,
  setError,
}: UseTableDataLoaderOptions) {
  const loadSeqRef = useRef(0);

  const loadTables = useCallback(async () => {
    const seq = ++loadSeqRef.current;
    setLoading(true);
    setError(null);
    try {
      // A failed bill read is unknown occupancy, never evidence that all tables are free.
      let billsFailed = false;
      const [tableData, billData] = await Promise.all([
        listTablesScoped(sessionToken, section ?? undefined),
        listOpenBillsScoped(sessionToken).catch(() => {
          billsFailed = true;
          return [] as HeldCartRow[];
        }),
      ]);
      if (seq !== loadSeqRef.current) return;
      setBillsUnknown(billsFailed);
      const loadedTables = asArray<typeof tableData[number]>(tableData);
      setTables(loadedTables);
      if (section === null) setTablePool(loadedTables);
      setOpenBills(asArray<typeof billData[number]>(billData));
    } catch (err) {
      if (seq !== loadSeqRef.current) return;
      setError(l10nErrorMessage(err, l10n, 'app-error-generic'));
    } finally {
      if (seq === loadSeqRef.current) setLoading(false);
    }
  }, [sessionToken, section, l10n, setTables, setTablePool, setOpenBills, setBillsUnknown, setLoading, setError]);

  return loadTables;
}
