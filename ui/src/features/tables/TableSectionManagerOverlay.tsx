import type { ReactLocalization } from '@fluent/react';
import type { FormEvent } from 'react';
import type { Table } from '@/api/tables';
import { SectionManager } from './SectionManager';

export interface TableSectionManagerOverlayProps {
  visible: boolean;
  sections: string[];
  tables: Table[];
  newSectionInput: string;
  editingSectionName: string | null;
  editSectionInput: string;
  l10n: ReactLocalization;
  onClose: () => void;
  onAdd: (event: FormEvent) => void;
  onNewSectionInputChange: (value: string) => void;
  onEditSectionInputChange: (value: string) => void;
  onStartRename: (section: string) => void;
  onCancelRename: () => void;
  onRename: (section: string, name: string) => void;
  onDelete: (section: string) => void;
}

/** Renders the section manager conditionally as a screen overlay. */
export function TableSectionManagerOverlay({ visible, sections, tables, newSectionInput, editingSectionName, editSectionInput, l10n, onClose, onAdd, onNewSectionInputChange, onEditSectionInputChange, onStartRename, onCancelRename, onRename, onDelete }: TableSectionManagerOverlayProps) {
  if (!visible) return null;
  return <SectionManager sections={sections} tables={tables} newSectionInput={newSectionInput} editingSectionName={editingSectionName} editSectionInput={editSectionInput} l10n={l10n} onClose={onClose} onAdd={onAdd} onNewSectionInputChange={onNewSectionInputChange} onEditSectionInputChange={onEditSectionInputChange} onStartRename={onStartRename} onCancelRename={onCancelRename} onRename={onRename} onDelete={onDelete} />;
}
