import type { ReactLocalization } from '@fluent/react';

export const TABLE_STATUS_LABEL_IDS: Record<string, string> = {
  available: 'tables-available',
  occupied: 'tables-occupied',
  reserved: 'tables-reserved',
  cleaning: 'tables-cleaning',
};

export function getTableStatusLabel(l10n: ReactLocalization, status: string): string {
  return l10n.getString(TABLE_STATUS_LABEL_IDS[status] ?? 'tables-status-unknown');
}
