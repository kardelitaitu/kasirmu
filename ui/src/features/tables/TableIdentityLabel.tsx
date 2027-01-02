interface TableIdentityLabelProps {
  name: string;
}

export function TableIdentityLabel({ name }: TableIdentityLabelProps) {
  return <span className="tables-table-name">{name}</span>;
}
