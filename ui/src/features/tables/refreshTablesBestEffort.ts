export async function refreshTablesBestEffort(loadTables: () => Promise<unknown>): Promise<void> {
  try {
    await loadTables();
  } catch {
    // The mutation's caller reports its primary failure.
  }
}
