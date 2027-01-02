import { useCallback, useEffect, useRef, useState } from 'react';
import { getSettingScoped, setSettingScoped } from '@/api/settings';
import { listSectionsScoped } from '@/api/tables';
import { asArray } from '@/utils/ipc-payload';

/** Owns section loading, the live list, and serialized persistence writes. */
export function useSectionListState(sessionToken: string) {
  const [sections, setSections] = useState<string[]>([]);
  const sectionsRef = useRef<string[]>([]);
  sectionsRef.current = sections;

  const sectionsSeqRef = useRef(0);
  const loadSections = useCallback(async () => {
    if (!sessionToken) return;
    const seq = ++sectionsSeqRef.current;
    try {
      const [data, customRaw] = await Promise.all([
        listSectionsScoped(sessionToken).catch(() => []),
        getSettingScoped(sessionToken, 'restaurant.table_sections').catch(() => null),
      ]);
      const dbSections = asArray<string>(data);
      let customSections: string[] = [];
      if (customRaw) {
        try {
          const parsed: unknown = JSON.parse(customRaw);
          if (Array.isArray(parsed)) {
            customSections = parsed
              .filter((item): item is string => typeof item === 'string')
              .map((item) => item.trim())
              .filter((item) => item.length > 0);
          }
        } catch {
          // Ignore malformed optional custom section settings.
        }
      }
      if (seq !== sectionsSeqRef.current) return;
      setSections(Array.from(new Set(['Main', ...customSections, ...dbSections])));
    } catch {
      if (seq === sectionsSeqRef.current) setSections(['Main']);
    }
  }, [sessionToken, setSections]);

  useEffect(() => {
    void loadSections();
  }, [loadSections]);

  // Every mutation persists a complete snapshot. Keep writes in mutation order
  // so an earlier slow request cannot overwrite a later section change.
  const sectionListWriteChainRef = useRef<Promise<void> | null>(null);
  const sectionListWriteSeqRef = useRef(0);
  const persistSectionList = useCallback((token: string, updated: string[]): Promise<void> => {
    sectionListWriteSeqRef.current += 1;
    const write = () => setSettingScoped(token, 'restaurant.table_sections', JSON.stringify(updated));
    const chain = sectionListWriteChainRef.current;
    const run = chain ? chain.then(write) : write();
    const tail = run.catch(() => undefined);
    sectionListWriteChainRef.current = tail;
    void tail.then(() => {
      if (sectionListWriteChainRef.current === tail) sectionListWriteChainRef.current = null;
    });
    return run;
  }, []);

  const addingSectionRef = useRef<Set<string>>(new Set());

  /** Add a section optimistically and roll it back if persistence refuses it. */
  const addSection = useCallback(async (name: string): Promise<{ ok: true } | { ok: false; error: unknown }> => {
    const trimmed = name.trim();
    if (!trimmed) return { ok: false, error: new Error('empty section name') };
    if (addingSectionRef.current.has(trimmed)) return { ok: false, error: new Error('section add already in flight') };
    if (sectionsRef.current.includes(trimmed)) return { ok: true };
    addingSectionRef.current.add(trimmed);
    const updated = Array.from(new Set([...sectionsRef.current, trimmed]));
    setSections(updated);
    const writeSeq = sectionListWriteSeqRef.current + 1;
    try {
      await persistSectionList(sessionToken, updated);
      return { ok: true };
    } catch (error) {
      setSections((prev) => prev.filter((section) => section !== trimmed));
      if (sectionListWriteSeqRef.current > writeSeq) {
        await persistSectionList(sessionToken, sectionsRef.current.filter((section) => section !== trimmed)).catch(() => undefined);
      }
      return { ok: false, error };
    } finally {
      addingSectionRef.current.delete(trimmed);
    }
  }, [persistSectionList, sessionToken]);

  return { sections, setSections, sectionsRef, sectionListWriteSeqRef, persistSectionList, loadSections, addSection };
}
