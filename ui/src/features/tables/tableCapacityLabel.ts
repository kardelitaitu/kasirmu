export function tableCapacityLabel(capacity: number, section?: string | null): string {
  return `${capacity} seats${section ? ' · ' + section : ''}`;
}
