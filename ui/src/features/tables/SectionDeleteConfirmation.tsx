import { requiredLocalized } from '@/components';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import type { ReactLocalization } from '@fluent/react';

interface SectionDeleteConfirmationProps {
  sectionName: string | null;
  deleting: boolean;
  l10n: ReactLocalization;
  onCancel: () => void;
  onConfirm: () => void;
}

export function SectionDeleteConfirmation({ sectionName, deleting, l10n, onCancel, onConfirm }: SectionDeleteConfirmationProps) {
  return <ConfirmDialog open={sectionName !== null} onCancel={onCancel} onConfirm={onConfirm} title={requiredLocalized(l10n, 'tables-delete-section')} message={requiredLocalized(l10n, 'tables-delete-section-confirm', { section: sectionName ?? '' })} variant="danger" loading={deleting} />;
}
