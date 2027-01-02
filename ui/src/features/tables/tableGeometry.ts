export interface TableSize {
  width: number;
  height: number;
}

export function tableSizeFromRecord(record: { width?: number | null; height?: number | null }): TableSize {
  return { width: record.width ?? 8, height: record.height ?? 8 };
}

export function tablePositionFromRecord(record: { pos_x?: number | null; pos_y?: number | null }): { x: number; y: number } {
  return { x: record.pos_x ?? 0, y: record.pos_y ?? 0 };
}

export function pointerDeltaPercent(
  start: { x: number; y: number },
  current: { x: number; y: number },
  bounds: { width: number; height: number },
): { x: number; y: number } {
  return {
    x: ((current.x - start.x) / bounds.width) * 100,
    y: ((current.y - start.y) / bounds.height) * 100,
  };
}

export function hasPositiveBounds(bounds: { width: number; height: number }): boolean {
  return bounds.width > 0 && bounds.height > 0;
}

/** Applies the floorplan's even-step and footprint bounds to a resized table. */
export function resizeTableFromPointer(
  start: TableSize,
  deltaPercent: TableSize,
  shape: string,
): TableSize {
  let width = Math.max(6, Math.min(40, Math.round((start.width + deltaPercent.width) / 2) * 2));
  let height = Math.max(6, Math.min(40, Math.round((start.height + deltaPercent.height) / 2) * 2));
  if (shape === 'circle' || shape === 'square') {
    const size = Math.max(width, height);
    width = size;
    height = size;
  }
  return { width, height };
}

/** Computes a snapped table position constrained to the floorplan bounds. */
export function moveTableFromPointer(
  start: { x: number; y: number },
  deltaPercent: { x: number; y: number },
  size: TableSize,
): { x: number; y: number } {
  const width = Math.max(size.width, 2);
  const height = Math.max(size.height, 2);
  return {
    x: Math.max(0, Math.min(100 - width, Math.round((start.x + deltaPercent.x) / 5) * 5)),
    y: Math.max(0, Math.min(100 - height, Math.round((start.y + deltaPercent.y) / 5) * 5)),
  };
}
export interface TableArrangeSize { width: number; height: number }

export function sizeForTableShape(shape: string, width: number, height: number): TableArrangeSize {
  let nextWidth = width;
  let nextHeight = height;
  if (shape === 'rectangle') {
    nextWidth = Math.max(16, nextWidth);
    nextHeight = Math.min(12, nextHeight);
  } else if (shape === 'booth') {
    nextWidth = Math.max(18, nextWidth);
    nextHeight = Math.max(14, nextHeight);
  } else if (shape === 'circle' || shape === 'square') {
    const size = Math.max(10, Math.min(18, Math.round((nextWidth + nextHeight) / 2)));
    nextWidth = size;
    nextHeight = size;
  }
  return { width: nextWidth, height: nextHeight };
}

export function tableSizeForShape(
  record: { width?: number | null; height?: number | null },
  shape: string,
): TableArrangeSize {
  const size = tableSizeFromRecord(record);
  return sizeForTableShape(shape, size.width, size.height);
}

export function adjustTableSizeFromRecord(
  record: { width?: number | null; height?: number | null },
  shape: string,
  deltaWidth: number,
  deltaHeight: number,
): TableArrangeSize {
  const size = tableSizeFromRecord(record);
  return adjustTableSize(shape, size.width, size.height, deltaWidth, deltaHeight);
}

export function adjustTableSize(shape: string, width: number, height: number, deltaWidth: number, deltaHeight: number): TableArrangeSize {
  let nextWidth = Math.max(6, Math.min(40, width + deltaWidth));
  let nextHeight = Math.max(6, Math.min(40, height + deltaHeight));
  if (shape === 'circle' || shape === 'square') {
    const size = Math.max(6, Math.min(40, width + (deltaWidth !== 0 ? deltaWidth : deltaHeight)));
    nextWidth = size;
    nextHeight = size;
  }
  return { width: nextWidth, height: nextHeight };
}
