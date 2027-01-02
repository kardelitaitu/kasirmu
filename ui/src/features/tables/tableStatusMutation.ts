export type TableStatusMutation =
  | { kind: 'status'; status: 'reserved' | 'available' }
  | { kind: 'release' };

export function tableStatusMutation(status: string): TableStatusMutation {
  if (status === 'available') return { kind: 'status', status: 'reserved' };
  if (status === 'occupied') return { kind: 'release' };
  return { kind: 'status', status: 'available' };
}
