//! Per-currency medians and quadrant classification for the menu-engineering report.
//!
//! `MENU-ENGINEERING-QUADRANTS-MIX-CURRENCIES-01`: the report publishes ONE
//! `median_margin` for a row set that may hold several currencies, and this screen
//! classified every row against it. A $5.00 contribution margin was then compared
//! with a threshold dominated by rupiah rows, so a profitable dollar item was filed
//! as a Dog ("re-price or drop it") for being numerically small, and the scatter
//! plotted both currencies on one minor-unit axis.
//!
//! The arithmetic mirrors `crates/kasirmu-reporting/src/menu_engineering.rs`:
//! the published medians are THRESHOLDS, not averages -- for margins {4, 5} the
//! exact median is 4.5 and the threshold is 5, because `4 >= 4.5` is false while
//! `5 >= 4.5` is true (see the struct note and `MarginMedian`). `medianThreshold`
//! reproduces exactly that (the ceil of the mean of an even-length set's two
//! middle values), so a row classified here agrees with `classify_quadrant`.

import type { MenuEngineeringRow, MenuQuadrant } from '@/api/reports';

/** The medians the report publishes for the whole row set (one number each). */
export interface MenuPublishedMedians {
  medianVolume: number;
  /** In minor units, so it only means something within ONE currency. */
  medianMargin: number;
}

/** One currency's rows with the medians THEY are judged against. */
export interface MenuCurrencyGroup {
  /** ISO code these rows price in. */
  code: string;
  /** Rows of this currency, in report order. */
  rows: MenuEngineeringRow[];
  /** Threshold for `total_volume >=` inside this group. */
  medianVolume: number;
  /** Threshold for `total_margin_minor >=` inside this group, in its own minor units. */
  medianMargin: number;
}

export interface AnnotatedMenuRow extends MenuEngineeringRow {
  quadrant: MenuQuadrant;
  /** The currency group this row was judged inside. */
  groupCode: string;
}

/**
 * The median THRESHOLD of a set of integers: the middle value for an odd count,
 * and the ceil of the two middle values' mean for an even one.
 *
 * Ceil, not round: the Rust report publishes `median_margin` as "the ceil of the
 * exact median" because the comparison is `value >= threshold`, and a product
 * exactly at the median must count as high even when the median falls between two
 * integers ({4, 5} -> 5). An empty set reports 0, the same convention as the
 * backend's zero medians for an empty result.
 */
export function medianThreshold(values: readonly number[]): number {
  if (values.length === 0) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  const mid = sorted.length >> 1;
  if (sorted.length % 2 === 1) return sorted[mid] as number;
  const lower = sorted[mid - 1] as number;
  const upper = sorted[mid] as number;
  return Math.ceil((lower + upper) / 2);
}

/**
 * Star / Plowhorse / Puzzle / Dog for one row against its OWN currency's medians.
 *
 * "High" means at or above the median on both axes, matching
 * `classify_quadrant` in the reporting crate (a row exactly on both medians is a
 * Star).
 */
export function classifyQuadrant(
  volume: number,
  margin: number,
  medianVolume: number,
  medianMargin: number,
): MenuQuadrant {
  const volumeHigh = volume >= medianVolume;
  const marginHigh = margin >= medianMargin;
  if (volumeHigh && marginHigh) return 'Star';
  if (volumeHigh && !marginHigh) return 'Plowhorse';
  if (!volumeHigh && marginHigh) return 'Puzzle';
  return 'Dog';
}

/**
 * Split the report's rows into one group per currency, each with its own thresholds.
 *
 * Sorted by code so the history and the chart order are deterministic; a report
 * that prices in one currency yields exactly one group and the screen renders
 * exactly the layout it always did.
 */
export function groupMenuRows(
  rows: readonly MenuEngineeringRow[],
  published?: MenuPublishedMedians,
): MenuCurrencyGroup[] {
  const byCode = new Map<string, MenuEngineeringRow[]>();
  for (const row of rows) {
    const code = row.currency;
    const bucket = byCode.get(code);
    if (bucket) bucket.push(row);
    else byCode.set(code, [row]);
  }
  const groups = [...byCode.keys()].sort().map((code) => {
    const groupRows = byCode.get(code) as MenuEngineeringRow[];
    return {
      code,
      rows: groupRows,
      medianVolume: medianThreshold(groupRows.map((r) => r.total_volume)),
      medianMargin: medianThreshold(groupRows.map((r) => r.total_margin_minor)),
    };
  });
  // ONE currency: the report's own thresholds are authoritative and are what every
  // existing behaviour was built on, so they win. They are a single number, though,
  // and a single number cannot be a threshold for two currencies -- that is the
  // defect this module exists for, and why the computed medians take over the
  // moment a second code appears.
  if (groups.length === 1 && published) {
    const only = groups[0] as MenuCurrencyGroup;
    return [{ ...only, medianVolume: published.medianVolume, medianMargin: published.medianMargin }];
  }
  return groups;
}

/**
 * Every row annotated with the quadrant its OWN currency's medians give it.
 *
 * This is what the table, the CSV and the KPI counts read: one classification
 * function, one set of thresholds, so a row cannot be a Star in the chart and a
 * Dog in the table.
 */
export function annotateRows(
  rows: readonly MenuEngineeringRow[],
  published?: MenuPublishedMedians,
): AnnotatedMenuRow[] {
  const annotated: AnnotatedMenuRow[] = [];
  for (const group of groupMenuRows(rows, published)) {
    for (const row of group.rows) {
      annotated.push({
        ...row,
        groupCode: group.code,
        quadrant: classifyQuadrant(row.total_volume, row.total_margin_minor, group.medianVolume, group.medianMargin),
      });
    }
  }
  return annotated;
}
