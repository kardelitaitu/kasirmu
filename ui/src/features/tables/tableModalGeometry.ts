export interface TableModalGeometry { width: number; height: number }

export function geometryForTableEdit(
  shape: string,
  previousShape: string | null | undefined,
  previousWidth: number | null | undefined,
  previousHeight: number | null | undefined,
): TableModalGeometry {
  const width = previousWidth ?? 8;
  const height = previousHeight ?? 8;
  return {
    width: (shape === 'rectangle' || shape === 'booth') && previousShape !== 'rectangle' && previousShape !== 'booth'
      ? Math.max(width, 18)
      : width,
    height: shape === 'booth' && previousShape !== 'booth' ? Math.max(height, 14) : height,
  };
}

export function geometryForNewTable(shape: string): TableModalGeometry {
  return {
    width: shape === 'rectangle' || shape === 'booth' ? 18 : 12,
    height: shape === 'booth' ? 14 : 12,
  };
}

export function tablePositionForIndex(index: number): { pos_x: number; pos_y: number } {
  return {
    pos_x: Math.min(80, 10 + (index % 4) * 22),
    pos_y: Math.min(80, 10 + Math.floor(index / 4) * 20),
  };
}
