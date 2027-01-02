import { useCallback, useRef, useState, type FormEvent, type SetStateAction, type Dispatch } from 'react';
import type { ReactLocalization } from '@fluent/react';
import type { Table } from '@/api/tables';
import { updateTableScoped } from '@/api/tables';
import { l10nErrorMessage } from '@/utils/app-error';
import { tablesForSection } from './tableVisibility';
import { tablesWithSection } from './tableStateOperations';
import {
  normalizeSectionName,
  normalizedSectionRename,
  renameSectionInList,
  restoreSectionAt,
  rollbackRenamedSection,
  sectionDeletePlan,
} from './sectionListOperations';
import { useSectionListState } from './useSectionListState';
import type { ToastContextValue } from '@/components/Toast';

export interface UseTableSectionsOptions {
  sessionToken: string;
  tables: Table[];
  l10n: ReactLocalization;
  addToast: ToastContextValue['addToast'];
  loadTablesRef: { current: () => Promise<unknown> };
}

export interface UseTableSectionsResult {
  sections: string[];
  setSections: Dispatch<SetStateAction<string[]>>;
  sectionsRef: { current: string[] };
  section: string | null;
  setSection: (section: string | null) => void;
  showManageSections: boolean;
  newSectionInput: string;
  editingSectionName: string | null;
  editSectionInput: string;
  pendingSectionDelete: string | null;
  deletingSection: boolean;
  openManageSections: () => void;
  closeManageSections: () => void;
  setNewSectionInput: (value: string) => void;
  setEditSectionInput: (value: string) => void;
  startRenameSection: (name: string) => void;
  cancelRenameSection: () => void;
  handleAddSection: (event: FormEvent) => Promise<void>;
  handleRenameSection: (oldName: string, newName: string) => Promise<void>;
  handleDeleteSection: (name: string) => void;
  confirmDeleteSection: () => Promise<void>;
  cancelDeleteSection: () => void;
}

export function useTableSections({ sessionToken, tables, l10n, addToast, loadTablesRef }: UseTableSectionsOptions): UseTableSectionsResult {
  const state = useSectionListState(sessionToken);
  const { sections, setSections, sectionsRef, sectionListWriteSeqRef, persistSectionList, addSection } = state;
  const [section, setSection] = useState<string | null>(null);
  const [showManageSections, setShowManageSections] = useState(false);
  const [newSectionInput, setNewSectionInput] = useState('');
  const [editingSectionName, setEditingSectionName] = useState<string | null>(null);
  const [editSectionInput, setEditSectionInput] = useState('');
  const [pendingSectionDelete, setPendingSectionDelete] = useState<string | null>(null);
  const [deletingSection, setDeletingSection] = useState(false);
  const renamingSectionRef = useRef<Set<string>>(new Set());

  const openManageSections = useCallback(() => setShowManageSections(true), []);
  const closeManageSections = useCallback(() => {
    setShowManageSections(false);
    setNewSectionInput('');
    setEditingSectionName(null);
    setEditSectionInput('');
  }, []);
  const startRenameSection = useCallback((name: string) => {
    setEditingSectionName(name);
    setEditSectionInput(name);
  }, []);
  const cancelRenameSection = useCallback(() => {
    setEditingSectionName(null);
    setEditSectionInput('');
  }, []);

  const handleAddSection = useCallback(async (event: FormEvent) => {
    event.preventDefault();
    const trimmed = normalizeSectionName(newSectionInput);
    if (!trimmed || !sessionToken) return;
    const result = await addSection(trimmed);
    switch (result.status) {
      case 'added':
        addToast({ message: l10n.getString('tables-toast-section-added', { section: trimmed }), type: 'success' });
        setSection(trimmed);
        setNewSectionInput('');
        break;
      case 'duplicate':
        // A duplicate is a selection, not a write.
        setSection(trimmed);
        setNewSectionInput('');
        break;
      case 'in-flight':
        // The first submit owns the outcome. Keep the input intact so a
        // refused write can be retried without retyping the section name.
        break;
      case 'failed':
        addToast({ message: l10nErrorMessage(result.error, l10n, 'tables-action-error'), type: 'error' });
        break;
    }
  }, [newSectionInput, sessionToken, addSection, addToast, l10n]);

  const handleRenameSection = useCallback(async (oldName: string, newName: string) => {
    const trimmed = normalizedSectionRename(oldName, newName, sectionsRef.current);
    if (!trimmed || !sessionToken) {
      setEditingSectionName(null);
      return;
    }
    if (renamingSectionRef.current.has(oldName)) return;
    renamingSectionRef.current.add(oldName);
    let persisted = false;
    let writeSeq: number | null = null;
    const movedTables: Table[] = [];
    try {
      const tablesInSection = tablesForSection(tables, oldName);
      if (tablesInSection.length > 0) {
        const results = await Promise.allSettled(tablesInSection.map((table) => updateTableScoped(sessionToken, tablesWithSection([table], trimmed)[0]!)));
        for (const result of results) if (result.status === 'fulfilled') movedTables.push(result.value);
        const refused = results.find((result): result is PromiseRejectedResult => result.status === 'rejected');
        if (refused) throw refused.reason;
      }
      const updated = renameSectionInList(sectionsRef.current, oldName, trimmed);
      setSections(updated);
      writeSeq = sectionListWriteSeqRef.current + 1;
      await persistSectionList(sessionToken, updated);
      persisted = true;
      if (section === oldName) setSection(trimmed);
      setEditingSectionName(null);
      setEditSectionInput('');
      await loadTablesRef.current();
      addToast({ message: l10n.getString('tables-toast-section-renamed', { section: trimmed }), type: 'success' });
    } catch (error) {
      if (!persisted && movedTables.length > 0) await Promise.allSettled(movedTables.map((table) => updateTableScoped(sessionToken, tablesWithSection([table], oldName)[0]!)));
      if (writeSeq !== null && !persisted) {
        setSections((prev) => rollbackRenamedSection(prev, oldName, trimmed));
        if (sectionListWriteSeqRef.current > writeSeq) await persistSectionList(sessionToken, rollbackRenamedSection(sectionsRef.current, oldName, trimmed)).catch(() => undefined);
      }
      addToast({ message: l10nErrorMessage(error, l10n, 'tables-action-error'), type: 'error' });
    } finally {
      renamingSectionRef.current.delete(oldName);
    }
  }, [sessionToken, tables, section, loadTablesRef, addToast, l10n, persistSectionList, sectionsRef, sectionListWriteSeqRef, setSections]);

  const handleDeleteSection = useCallback((name: string) => {
    if (name !== 'Main') setPendingSectionDelete(name);
  }, []);
  const cancelDeleteSection = useCallback(() => setPendingSectionDelete(null), []);

  const confirmDeleteSection = useCallback(async () => {
    const secName = pendingSectionDelete;
    setPendingSectionDelete(null);
    if (!sessionToken || secName === null || secName === 'Main') return;
    const tablesInSection = tablesForSection(tables, secName);
    const movedTables: Table[] = [];
    const moveRowsBack = async () => {
      if (movedTables.length > 0) await Promise.allSettled(movedTables.map((table) => updateTableScoped(sessionToken, tablesWithSection([table], secName)[0]!)));
    };
    if (tablesInSection.length > 0) {
      const results = await Promise.allSettled(tablesInSection.map((table) => updateTableScoped(sessionToken, tablesWithSection([table], 'Main')[0]!)));
      for (const result of results) if (result.status === 'fulfilled') movedTables.push(result.value);
      const refused = results.find((result): result is PromiseRejectedResult => result.status === 'rejected');
      if (refused) {
        await moveRowsBack();
        addToast({ message: l10nErrorMessage(refused.reason, l10n, 'tables-action-error'), type: 'error' });
        return;
      }
    }
    const { removedIndex, updated } = sectionDeletePlan(sectionsRef.current, secName);
    setSections(updated);
    let persisted = false;
    const writeSeq = sectionListWriteSeqRef.current + 1;
    try {
      await persistSectionList(sessionToken, updated);
      persisted = true;
      if (section === secName) setSection(null);
      await loadTablesRef.current();
      addToast({ message: l10n.getString('tables-toast-section-deleted', { section: secName }), type: 'success' });
    } catch (error) {
      if (!persisted) {
        await moveRowsBack();
        setSections((prev) => restoreSectionAt(prev, secName, removedIndex));
        if (sectionListWriteSeqRef.current > writeSeq) await persistSectionList(sessionToken, restoreSectionAt(sectionsRef.current, secName, removedIndex)).catch(() => undefined);
      }
      addToast({ message: l10nErrorMessage(error, l10n, 'tables-action-error'), type: 'error' });
    }
  }, [pendingSectionDelete, sessionToken, tables, section, loadTablesRef, addToast, l10n, persistSectionList, sectionsRef, sectionListWriteSeqRef, setSections]);

  const confirmDeleteWithBusy = useCallback(async () => {
    setDeletingSection(true);
    try { await confirmDeleteSection(); } finally { setDeletingSection(false); }
  }, [confirmDeleteSection]);

  return { sections, setSections, sectionsRef, section, setSection, showManageSections, newSectionInput, editingSectionName, editSectionInput, pendingSectionDelete, deletingSection, openManageSections, closeManageSections, setNewSectionInput, setEditSectionInput, startRenameSection, cancelRenameSection, handleAddSection, handleRenameSection, handleDeleteSection, confirmDeleteSection: confirmDeleteWithBusy, cancelDeleteSection };
}
