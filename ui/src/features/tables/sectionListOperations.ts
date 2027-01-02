export function renameSectionInList(sections: string[], oldName: string, newName: string): string[] {
  return sections.map((section) => (section === oldName ? newName : section));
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
