import type { MouseEvent, PointerEvent } from 'react';
import type { ReactLocalization } from '@fluent/react';
import type { HeldCartRow } from '@/api/sales';
import type { Table } from '@/api/tables';
import { FloorplanTableCard } from './FloorplanTableCard';

interface FloorplanTableListProps {
  visibleTables: Table[];
  getTableBill: (tableName: string) => HeldCartRow | undefined;
  arrangeMode: boolean;
  arrangeSelectedTableId: string | null;
  draggingTableId: string | null;
  pendingId: string | null;
  l10n: ReactLocalization;
  onOpen: (table: Table) => void;
  onSelectArrange: (table: Table) => void;
  onContextMenu: (event: MouseEvent<HTMLButtonElement>, table: Table) => void;
  onPointerDown: (event: PointerEvent<HTMLButtonElement>, table: Table) => void;
  onPointerMove: (event: PointerEvent<HTMLButtonElement>, table: Table) => void;
  onPointerUp: (event: PointerEvent<HTMLButtonElement>, table: Table) => void;
  onResizePointerDown: (event: PointerEvent<HTMLSpanElement>, table: Table) => void;
  onResizePointerMove: (event: PointerEvent<HTMLSpanElement>, table: Table) => void;
  onResizePointerUp: (event: PointerEvent<HTMLSpanElement>, table: Table) => void;
}

export function FloorplanTableList({
  visibleTables,
  getTableBill,
  arrangeMode,
  arrangeSelectedTableId,
  draggingTableId,
  pendingId,
  l10n,
  onOpen,
  onSelectArrange,
  onContextMenu,
  onPointerDown,
  onPointerMove,
  onPointerUp,
  onResizePointerDown,
  onResizePointerMove,
  onResizePointerUp,
}: FloorplanTableListProps) {
  return visibleTables.map((table) => {
    const bill = getTableBill(table.name);
    return <FloorplanTableCard
      key={table.id}
      table={table}
      bill={bill}
      arrangeMode={arrangeMode}
      arrangeSelected={arrangeMode && arrangeSelectedTableId === table.id}
      dragging={draggingTableId === table.id}
      pending={pendingId === table.id}
      l10n={l10n}
      onOpen={() => onOpen(table)}
      onSelectArrange={() => onSelectArrange(table)}
      onContextMenu={(event) => onContextMenu(event, table)}
      onPointerDown={(event) => onPointerDown(event, table)}
      onPointerMove={(event) => onPointerMove(event, table)}
      onPointerUp={(event) => onPointerUp(event, table)}
      onResizePointerDown={(event) => onResizePointerDown(event, table)}
      onResizePointerMove={(event) => onResizePointerMove(event, table)}
      onResizePointerUp={(event) => onResizePointerUp(event, table)}
    />;
  });
}
