export function sectionBadgeLabel(total: number, occupied: number): string {
  return occupied > 0 ? `${occupied}/${total}` : `${total}`;
}
