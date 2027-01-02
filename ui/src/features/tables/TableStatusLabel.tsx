import type { ReactNode } from 'react';

interface TableStatusLabelProps {
  children: ReactNode;
}

export function TableStatusLabel({ children }: TableStatusLabelProps) {
  return <span className="tables-table-status">{children}</span>;
}
