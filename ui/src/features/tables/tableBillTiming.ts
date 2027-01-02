export interface TableBillTiming {
  elapsedMinutes: number | null;
  isSlaWarn: boolean;
  isSlaCritical: boolean;
}

export function getTableBillTiming(createdAt: string | null | undefined, now = Date.now()): TableBillTiming {
  const elapsedMinutes = createdAt ? Math.max(0, Math.floor((now - new Date(createdAt).getTime()) / 60000)) : null;
  return { elapsedMinutes, isSlaWarn: elapsedMinutes !== null && elapsedMinutes >= 60, isSlaCritical: elapsedMinutes !== null && elapsedMinutes >= 90 };
}
