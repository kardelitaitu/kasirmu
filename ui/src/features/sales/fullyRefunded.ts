/**
 * Has every unit of this sale already come back?
 *
 * REFUND-ACTION-ALWAYS-OFFERED-01: the history detail offered "Refund" for any
 * completed sale whose refund list had loaded, including a sale already refunded in
 * full — the action could only end in a server refusal ("refund total exceeds
 * refundable balance"). The refund dialog is now capped per line with the same
 * numbers (`RefundModal`), so the button must agree with it rather than promise a
 * write that cannot succeed.
 *
 * A sale with no lines (a legacy row) is never "fully refunded": there is nothing
 * to count, so the action stays available and the server stays the judge. The
 * same holds per line: an unknown (null/absent) or negative qty is not zero --
 * reading it as zero hid the action for a sale never refunded at all. A known
 * zero-qty line, by contrast, genuinely has nothing left to return.
 */
export interface RefundableLine {
  id: string;
  qty?: number | null;
}

export interface RefundLineLike {
  /** The foundation RefundLine wire key (snake_case). */
  sale_line_id: string;
  qty: number;
}

export interface RefundLike {
  lines: RefundLineLike[];
}

export function isFullyRefunded(lines: RefundableLine[], refunds: RefundLike[]): boolean {
  if (lines.length === 0) return false;
  const returned = new Map<string, number>();
  for (const refund of refunds) {
    for (const line of refund.lines) {
      returned.set(line.sale_line_id, (returned.get(line.sale_line_id) ?? 0) + line.qty);
    }
  }
  return lines.every(
    (line) =>
      line.qty != null && line.qty >= 0 && (returned.get(line.id) ?? 0) >= line.qty,
  );
}
