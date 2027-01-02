import { useEffect, type Dispatch, type SetStateAction } from 'react';
import { getSettingScoped } from '@/api/settings';

interface UseTableFeatureSettingsOptions {
  sessionToken: string;
  setPrintBillEnabled: Dispatch<SetStateAction<boolean | null>>;
  setTableTransferEnabled: Dispatch<SetStateAction<boolean | null>>;
}

/** Loads optional table actions while ignoring results from a stale session. */
export function useTableFeatureSettings({
  sessionToken,
  setPrintBillEnabled,
  setTableTransferEnabled,
}: UseTableFeatureSettingsOptions) {
  useEffect(() => {
    if (!sessionToken) return;
    let cancelled = false;
    void getSettingScoped(sessionToken, 'restaurant.print_bill_action')
      .then((raw) => {
        if (!cancelled) setPrintBillEnabled(raw === null ? null : raw === 'true');
      })
      .catch(() => {
        if (!cancelled) setPrintBillEnabled(null);
      });
    void getSettingScoped(sessionToken, 'restaurant.table_transfer')
      .then((raw) => {
        if (!cancelled) setTableTransferEnabled(raw === null ? null : raw === 'true');
      })
      .catch(() => {
        if (!cancelled) setTableTransferEnabled(null);
      });
    return () => {
      cancelled = true;
    };
  }, [sessionToken, setPrintBillEnabled, setTableTransferEnabled]);
}
