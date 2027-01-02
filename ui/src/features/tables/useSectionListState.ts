import { useCallback, useRef, useState } from 'react';
import { setSettingScoped } from '@/api/settings';

/** Owns the live section list and serializes whole-list persistence writes. */
export function useSectionListState() {
  const [sections, setSections] = useState<string[]>([]);
  const sectionsRef = useRef<string[]>([]);
  sectionsRef.current = sections;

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

  return { sections, setSections, sectionsRef, sectionListWriteSeqRef, persistSectionList };
}
