import { useCallback, useState } from 'react';

export function useTableRefresh() {
  const [refreshKey, setRefreshKey] = useState(0);
  const retry = useCallback(() => setRefreshKey((key) => key + 1), []);
  return { refreshKey, retry };
}
