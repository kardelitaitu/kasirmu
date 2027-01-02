import type { PointerEvent } from 'react';

interface TableResizeHandleProps {
  tableName: string;
  onPointerDown: (event: PointerEvent<HTMLSpanElement>) => void;
  onPointerMove: (event: PointerEvent<HTMLSpanElement>) => void;
  onPointerUp: (event: PointerEvent<HTMLSpanElement>) => void;
}

export function TableResizeHandle({ tableName, onPointerDown, onPointerMove, onPointerUp }: TableResizeHandleProps) {
  return <span className="tables-table-resize-handle" data-testid={'tables-resize-handle-' + tableName} onPointerDown={onPointerDown} onPointerMove={onPointerMove} onPointerUp={onPointerUp} onPointerCancel={onPointerUp} aria-hidden="true">↘</span>;
}
