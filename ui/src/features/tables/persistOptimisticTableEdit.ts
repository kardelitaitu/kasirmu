import { updateTableScoped, type Table } from '@/api/tables';

export async function persistOptimisticTableEdit({
  sessionToken,
  table,
  rollback,
}: {
  sessionToken: string;
  table: Table;
  rollback: () => void;
}): Promise<void> {
  try {
    await updateTableScoped(sessionToken, table);
  } catch (error) {
    rollback();
    throw error;
  }
}
