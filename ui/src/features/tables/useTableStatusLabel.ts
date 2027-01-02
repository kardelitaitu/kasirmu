import { useCallback } from 'react';
import type { ReactLocalization } from '@fluent/react';
import { getTableStatusLabel } from './resolveTableStatusLabel';

export function useTableStatusLabel(l10n: ReactLocalization) {
  return useCallback((status: string) => getTableStatusLabel(l10n, status), [l10n]);
}
