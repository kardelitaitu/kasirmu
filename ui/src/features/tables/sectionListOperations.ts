export function renameSectionInList(sections: string[], oldName: string, newName: string): string[] {
  return sections.map((section) => (section === oldName ? newName : section));
}

export function appendSectionIfMissing(sections: string[], sectionName: string): string[] {
  return sections.includes(sectionName) ? sections : [...sections, sectionName];
}

export function sectionDeletePlan(sections: string[], sectionName: string): { updated: string[]; removedIndex: number } {
  return { updated: removeSectionFromList(sections, sectionName), removedIndex: sections.indexOf(sectionName) };
}

export function normalizeSectionName(name: string): string {
  return name.trim();
}

export function canRenameSectionInput(sections: string[], newName: string): boolean {
  const trimmed = newName.trim();
  return Boolean(trimmed) && !sections.includes(trimmed);
}

export function normalizedSectionRename(oldName: string, newName: string, sections: string[]): string | null {
  const trimmed = newName.trim();
  if (!trimmed || trimmed === oldName || sections.includes(trimmed)) return null;
  return trimmed;
}

export function mergeSectionLists(customSections: string[], dbSections: string[]): string[] {
  return Array.from(new Set(['Main', ...customSections, ...dbSections]));
}

export function parseCustomSections(value: string | null): string[] {
  if (!value) return [];
  try {
    const parsed: unknown = JSON.parse(value);
    return Array.isArray(parsed)
      ? parsed.filter((item): item is string => typeof item === 'string').map((item) => item.trim()).filter(Boolean)
      : [];
  } catch {
    return [];
  }
}

export function removeSectionFromList(sections: string[], sectionName: string): string[] {
  return sections.filter((section) => section !== sectionName);
}

export function restoreSectionAt(
  sections: string[],
  sectionName: string,
  index: number,
): string[] {
  if (sections.includes(sectionName)) return sections;
  const insertionIndex = Math.min(Math.max(index, 0), sections.length);
  return [
    ...sections.slice(0, insertionIndex),
    sectionName,
    ...sections.slice(insertionIndex),
  ];
}

export function rollbackRenamedSection(
  sections: string[],
  oldName: string,
  attemptedName: string,
): string[] {
  if (!sections.includes(attemptedName)) return sections;
  if (sections.includes(oldName)) return sections.filter((section) => section !== attemptedName);
  return renameSectionInList(sections, attemptedName, oldName);
}
