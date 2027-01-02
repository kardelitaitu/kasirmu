export interface TableStatusActionModel {
  id: string;
  label: string;
  variant: 'danger' | 'ghost' | 'primary';
}

export function tableStatusActionModel(status: string): TableStatusActionModel {
  return {
    id: status === 'occupied' ? 'tables-release' : status === 'available' ? 'tables-mark-reserved' : 'tables-mark-available',
    label: status === 'occupied' ? 'Release' : status === 'available' ? 'Mark Reserved' : 'Mark Available',
    variant: status === 'occupied' ? 'danger' : status === 'reserved' ? 'ghost' : 'primary',
  };
}
