//! The DRAW path of the canvas charts.
//!
//! chartsA11y.test.tsx proves the accessible text; the widgets mock the canvas
//! components away entirely. Nothing exercised the 2D drawing code, which is
//! where the division guards and the empty-data contracts live: a zero total,
//! a single point, or an all-zero heatmap each used to be a way to render NaN
//! into pixels. jsdom returns no 2D context, so a recording stub stands in and
//! the assertions read what the components actually asked the canvas to do.

import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import CanvasLineChart from '@/components/charts/CanvasLineChart';
import CanvasPieChart from '@/components/charts/CanvasPieChart';
import CanvasHeatmap from '@/components/charts/CanvasHeatmap';

interface Call {
  method: string;
  args: unknown[];
}

interface Recorder {
  ctx: CanvasRenderingContext2D;
  calls: Call[];
}

const byCanvas = new WeakMap<HTMLCanvasElement, Recorder>();

function recorderFor(canvas: HTMLCanvasElement): Recorder {
  const existing = byCanvas.get(canvas);
  if (existing) return existing;

  const calls: Call[] = [];
  const gradient = { addColorStop: vi.fn() };
  const ctx = new Proxy(
    {},
    {
      get(_target, prop: string) {
        if (prop === 'canvas') return canvas;
        if (prop === 'measureText') return () => ({ width: 10 });
        if (prop === 'createLinearGradient' || prop === 'createRadialGradient') {
          return () => gradient;
        }
        return (...args: unknown[]) => {
          calls.push({ method: prop, args });
        };
      },
      set(_target, prop: string, value: unknown) {
        // Property writes are part of what a chart ASKS the canvas to do:
        // fillStyle carries the interpolated cell colour, and the colour ladder
        // is only observable here (jsdom never rasterises it).
        calls.push({ method: 'set:' + String(prop), args: [value] });
        return true;
      },
    },
  ) as unknown as CanvasRenderingContext2D;

  const rec = { ctx, calls };
  byCanvas.set(canvas, rec);
  return rec;
}

const realRaf = globalThis.requestAnimationFrame;
const realRect = HTMLElement.prototype.getBoundingClientRect;
const realDpr = Object.getOwnPropertyDescriptor(window, 'devicePixelRatio');

function methods(r: Recorder): string[] {
  return r.calls.map((c) => c.method);
}

/**
 * Cells painted per pass. Each cell is a rounded rect plus a fill, and the hook
 * may paint more than one identical pass (mount effect + deps effect), so the
 * assertion is per-pass: 7 days x 24 hours.
 */
function cellsPainted(r: Recorder): number {
  const fills = methods(r).filter((m) => m === 'fill').length;
  const rects = methods(r).filter((m) => m === 'roundRect').length;
  expect(fills).toBe(rects);
  expect(fills % 168, `${fills} fills is not a whole number of 168-cell passes`).toBe(0);
  return fills;
}

function draws(): Recorder[] {
  return Array.from(document.querySelectorAll('canvas')).map((c) => recorderFor(c as HTMLCanvasElement));
}

beforeAll(() => {
  // Deterministic, synchronous frame: the hook coalesces draws via rAF and
  // jsdom's timer-backed version would make every assertion a race.
  globalThis.requestAnimationFrame = ((cb: FrameRequestCallback) => {
    cb(0);
    return 1;
  }) as typeof requestAnimationFrame;
  // jsdom reports a zero-size rect, which makes every chart's chartW/chartH
  // guard trip and would silently skip the whole draw path.
  HTMLElement.prototype.getBoundingClientRect = () =>
    ({ width: 300, height: 200, top: 0, left: 0, right: 300, bottom: 200, x: 0, y: 0, toJSON: () => ({}) }) as DOMRect;
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockImplementation(function (
    this: HTMLCanvasElement,
  ) {
    return recorderFor(this).ctx;
  } as never);
});

afterAll(() => {
  globalThis.requestAnimationFrame = realRaf;
  HTMLElement.prototype.getBoundingClientRect = realRect;
  if (realDpr) Object.defineProperty(window, 'devicePixelRatio', realDpr);
  vi.restoreAllMocks();
});

describe('CanvasLineChart — the polyline and its guards', () => {
  it('draws one segment per adjacent pair of points', () => {
    render(<CanvasLineChart data={[{ label: 'A', value: 1 }, { label: 'B', value: 5 }, { label: 'C', value: 3 }]} label="chart" />);
    const r = draws()[0]!;
    expect(methods(r)).toContain('stroke');
    expect(methods(r).filter((m) => m === 'lineTo').length).toBeGreaterThanOrEqual(2);
    // The gradient fill under the line is what makes it a chart, not a line.
    expect(methods(r)).toContain('fill');
  });

  it('skips drawing entirely for an empty dataset', () => {
    render(<CanvasLineChart data={[]} label="empty chart" />);
    const r = draws()[0]!;
    expect(methods(r)).not.toContain('stroke');
    expect(screen.getByRole('img', { name: 'empty chart' })).toBeInTheDocument();
  });

  it('survives a single point (divides by max(n-1, 1))', () => {
    render(<CanvasLineChart data={[{ label: 'Today', value: 42 }]} label="one point" />);
    const r = draws()[0]!;
    expect(methods(r)).toContain('stroke');
    for (const call of r.calls) {
      for (const arg of call.args) {
        expect(Number.isNaN(arg as number), `${call.method} received NaN`).toBe(false);
      }
    }
  });

  it('scales the backing store by the device pixel ratio', () => {
    Object.defineProperty(window, 'devicePixelRatio', { value: 2, configurable: true });
    const { container } = render(<CanvasLineChart data={[{ label: 'A', value: 1 }]} label="dpr" />);
    const canvas = container.querySelector('canvas')!;
    expect(canvas.width).toBe(600);
    expect(canvas.height).toBe(400);
  });
});

describe('CanvasPieChart — slices, donut and the zero-total guard', () => {
  it('draws two arcs per slice for a donut and labels the centre total', () => {
    render(
      <CanvasPieChart
        data={[{ name: 'Coffee', value: 60 }, { name: 'Tea', value: 40 }]}
        label="pie"
        formatValue={(v) => `$${v}`}
      />,
    );
    const r = draws()[0]!;
    // The hook draws once from its mount effect and once from the component's
    // effect, so each pass repeats whole: what must hold is TWO arcs per slice,
    // i.e. a multiple of 4 for two slices.
    const arcs = methods(r).filter((m) => m === 'arc').length;
    expect(arcs).toBeGreaterThan(0);
    expect(arcs % 4, `${arcs} arcs is not a whole number of passes over 2 slices`).toBe(0);
    const texts = r.calls.filter((c) => c.method === 'fillText').map((c) => String(c.args[0]));
    expect(texts).toContain('$100');
    expect(texts).toContain('Total');
  });

  it('draws a filled wedge for a pie (innerRadiusRatio 0)', () => {
    render(
      <CanvasPieChart data={[{ name: 'Only', value: 10 }]} label="pie" innerRadiusRatio={0} />,
    );
    const r = draws()[0]!;
    expect(methods(r)).toContain('moveTo');
    expect(methods(r)).toContain('closePath');
    expect(methods(r)).toContain('fill');
  });

  it('draws nothing when every slice is zero', () => {
    render(<CanvasPieChart data={[{ name: 'Empty', value: 0 }]} label="pie" />);
    const r = draws()[0]!;
    expect(methods(r)).not.toContain('fill');
    expect(methods(r)).not.toContain('stroke');
  });
});

describe('CanvasHeatmap — the 7x24 grid', () => {
  it('fills one cell per hour of every day and labels all seven rows', () => {
    render(
      <CanvasHeatmap
        data={[
          { dayOfWeek: 1, hour: 9, value: 5 },
          { dayOfWeek: 3, hour: 14, value: 9 },
        ]}
        label="heatmap"
      />,
    );
    const r = draws()[0]!;
    expect(cellsPainted(r)).toBeGreaterThan(0);
    const texts = r.calls.filter((c) => c.method === 'fillText').map((c) => String(c.args[0]));
    for (const day of ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat']) {
      expect(texts).toContain(day);
    }
  });

  it('an all-zero heatmap still draws the grid without NaN geometry', () => {
    render(<CanvasHeatmap data={[{ dayOfWeek: 2, hour: 3, value: 0 }]} label="heatmap" />);
    const r = draws()[0]!;
    expect(cellsPainted(r)).toBeGreaterThan(0);
    for (const call of r.calls) {
      for (const arg of call.args) {
        expect(Number.isNaN(arg as number), `${call.method} received NaN`).toBe(false);
      }
    }
  });

  it('ignores out-of-range cells instead of writing outside the grid', () => {
    render(
      <CanvasHeatmap
        data={[
          { dayOfWeek: 9, hour: 1, value: 3 },
          { dayOfWeek: 1, hour: 30, value: 4 },
        ]}
        label="heatmap"
      />,
    );
    const r = draws()[0]!;
    expect(cellsPainted(r)).toBeGreaterThan(0);
  });
});

/**
 * The cell LABELS and the colour ladder.
 *
 * The cases above mount with the suite-wide 300x200 rect, which makes every
 * cell 8.8 px wide -- under the chart's own `cw > 20` floor, so no value text
 * is ever painted. The value text is the whole point of a heatmap read off a
 * screen, so these cases set the container size per case and read what the
 * component asked the context to draw.
 */
describe('CanvasHeatmap — value labels and the colour ladder', () => {
  /** Override the suite rect for one case; returns the restore. */
  function setRect(width: number, height: number): () => void {
    const previous = HTMLElement.prototype.getBoundingClientRect;
    HTMLElement.prototype.getBoundingClientRect = () =>
      ({
        width,
        height,
        top: 0,
        left: 0,
        right: width,
        bottom: height,
        x: 0,
        y: 0,
        toJSON: () => ({}),
      }) as DOMRect;
    return () => {
      HTMLElement.prototype.getBoundingClientRect = previous;
    };
  }

  function fillStyles(r: Recorder): string[] {
    return r.calls.filter((c) => c.method === 'set:fillStyle').map((c) => String(c.args[0]));
  }

  it('skips the whole draw when the container has no area', () => {
    const restore = setRect(0, 0);
    try {
      render(<CanvasHeatmap data={[{ dayOfWeek: 1, hour: 1, value: 5 }]} label="collapsed heatmap" />);
      const r = draws()[0]!;
      // chartW would be -40: the guard returns before a single cell is painted,
      // and the accessible shell stays mounted so the data is not lost.
      expect(methods(r)).not.toContain('roundRect');
      expect(methods(r)).not.toContain('fillText');
      expect(screen.getByRole('img', { name: 'collapsed heatmap' })).toBeInTheDocument();
    } finally {
      restore();
    }
  });

  it('writes a compact value into every cell wide enough to hold one', () => {
    const restore = setRect(800, 200);
    try {
      render(
        <CanvasHeatmap
          data={[
            { dayOfWeek: 1, hour: 9, value: 1500 },
            { dayOfWeek: 0, hour: 0, value: 1000 },
            { dayOfWeek: 2, hour: 2, value: 800 },
          ]}
          label="labelled heatmap"
        />,
      );
      const r = draws()[0]!;
      const texts = r.calls.filter((c) => c.method === 'fillText').map((c) => String(c.args[0]));
      // 1500 is the grid max, so it is both the tallest bar and the white label.
      expect(texts).toContain('1.5k');
      expect(texts).toContain('1.0k');
      // Under 1000 the raw value is painted, not an abbreviation.
      expect(texts).toContain('800');
      const fills = fillStyles(r);
      expect(fills).toContain('#fff');
      // Everything between half and seven tenths of the max keeps the
      // secondary label colour instead of going white.
      expect(fills).toContain('#6b7280');
    } finally {
      restore();
    }
  });

  it('prefers the caller formatter over the built-in abbreviation', () => {
    const restore = setRect(800, 200);
    try {
      render(
        <CanvasHeatmap
          data={[{ dayOfWeek: 1, hour: 9, value: 1500 }]}
          label="formatted heatmap"
          formatValue={(v) => String(v) + ' sales'}
        />,
      );
      const r = draws()[0]!;
      const texts = r.calls.filter((c) => c.method === 'fillText').map((c) => String(c.args[0]));
      expect(texts).toContain('1500 sales');
      expect(texts).not.toContain('1.5k');
    } finally {
      restore();
    }
  });

  it('rounds a fractional value when no formatter is given', () => {
    const restore = setRect(800, 200);
    try {
      render(<CanvasHeatmap data={[{ dayOfWeek: 3, hour: 4, value: 12.6 }]} label="fractional heatmap" />);
      const r = draws()[0]!;
      const texts = r.calls.filter((c) => c.method === 'fillText').map((c) => String(c.args[0]));
      expect(texts).toContain('13');
    } finally {
      restore();
    }
  });

  it('interpolates between two three-digit hex stops', () => {
    const restore = setRect(800, 200);
    try {
      render(
        <CanvasHeatmap
          data={[{ dayOfWeek: 1, hour: 9, value: 1000 }]}
          label="three digit stops"
          colorLow="#abc"
          colorHigh="#def"
        />,
      );
      const r = draws()[0]!;
      const fills = fillStyles(r);
      // #abc expands to (170,187,204) and #def to (221,238,255): a full
      // intensity cell must come out as the high stop, and any interpolation
      // must be an rgb() triple rather than a hex string.
      expect(fills).toContain('rgb(221,238,255)');
      expect(fills.some((f) => /^rgb\(\d+,\d+,\d+\)$/.test(f))).toBe(true);
    } finally {
      restore();
    }
  });

  it('keeps the high stop when the low stop cannot be parsed', () => {
    const restore = setRect(800, 200);
    try {
      render(
        <CanvasHeatmap
          data={[{ dayOfWeek: 1, hour: 9, value: 1000 }]}
          label="bad low stop"
          colorLow="#zz"
          colorHigh="#abc"
        />,
      );
      const r = draws()[0]!;
      // A one- or two-character stop is not hex: interpolateColor returns the
      // HIGH colour untouched rather than painting black or NaN.
      expect(fillStyles(r)).toContain('#abc');
    } finally {
      restore();
    }
  });

  it('keeps the high stop when a six-digit stop is not hex', () => {
    const restore = setRect(800, 200);
    try {
      render(
        <CanvasHeatmap
          data={[{ dayOfWeek: 1, hour: 9, value: 1000 }]}
          label="non-hex six"
          colorLow="#gggggg"
          colorHigh="#def"
        />,
      );
      const r = draws()[0]!;
      expect(fillStyles(r)).toContain('#def');
    } finally {
      restore();
    }
  });

  it('accepts an rgb() stop as well as hex', () => {
    const restore = setRect(800, 200);
    try {
      render(
        <CanvasHeatmap
          data={[{ dayOfWeek: 1, hour: 9, value: 1000 }]}
          label="rgb stops"
          colorLow="#000"
          colorHigh="rgb(10, 20, 30)"
        />,
      );
      const r = draws()[0]!;
      expect(fillStyles(r)).toContain('rgb(10,20,30)');
    } finally {
      restore();
    }
  });
  it('refuses a three-digit stop whose digits are not hex', () => {
    const restore = setRect(800, 200);
    try {
      render(
        <CanvasHeatmap
          data={[{ dayOfWeek: 1, hour: 9, value: 1000 }]}
          label="non-hex three"
          colorLow="#ggg"
          colorHigh="#abc"
        />,
      );
      const r = draws()[0]!;
      // Each digit is doubled before parsing, so '#ggg' becomes 'gg' three
      // times and every channel is NaN: the stop is rejected, not painted as
      // rgb(NaN,NaN,NaN).
      expect(fillStyles(r)).toContain('#abc');
      expect(fillStyles(r).some((f) => f.includes('NaN'))).toBe(false);
    } finally {
      restore();
    }
  });
  it('falls back to the theme default stops when none are given', () => {
    const restore = setRect(800, 200);
    try {
      render(
        <CanvasHeatmap
          data={[
            { dayOfWeek: 1, hour: 9, value: 1000 },
            { dayOfWeek: 2, hour: 2, value: 500 },
          ]}
          label="default stops"
        />,
      );
      const r = draws()[0]!;
      const fills = fillStyles(r);
      // The defaults are read from the canvas CSS custom properties; jsdom
      // answers neither, so the documented fallbacks apply: #f3f4f6 low,
      // #4f46e5 high. Full intensity lands exactly on the high stop.
      expect(fills).toContain('rgb(79,70,229)');
      expect(fills).toContain('rgb(161,157,238)');
    } finally {
      restore();
    }
  });
});

// Two arms stay dark in CanvasLineChart and are recorded as ceilings rather
// than chased: `range = maxVal - minVal || 1` (line 61) can never take the
// `|| 1` because minVal includes 0 and maxVal at least 1, so the range is
// always >= 1; and `ctx.canvas ? ... : '#4f46e5'` (line 66) can never take its
// false arm because the very next line dereferences ctx.canvas in
// getComputedStyle, while useCanvasChart always hands the chart a real canvas.
describe('Canvas charts — the formatter, the label edge and the pie tail', () => {
  it('formats the axis, the accessible list and the last label of a dense series', () => {
    const data = Array.from({ length: 8 }, (_, i) => ({ label: `P${i + 1}`, value: i + 1 }));
    render(<CanvasLineChart data={data} label="dense" formatValue={(v) => `v${Math.round(v)}`} />);
    const r = draws()[0]!;
    const texts = r.calls.filter((c) => c.method === 'fillText').map((c) => String(c.args[0]));
    // Y-axis labels go through the caller's formatter, not Math.round.
    expect(texts).toContain('v8');
    // 8 points over a 228px plot gives step 2, so the stride loop paints
    // P1/P3/P5/P7 and the LAST label is painted by its own arm.
    expect(texts).toContain('P1');
    expect(texts).toContain('P7');
    expect(texts).toContain('P8');
    expect(screen.getByText('P1: v1')).toBeInTheDocument();
  });

  it('aggregates the pie tail and falls back to plain numbers without a formatter', () => {
    const data = [
      { name: 'Big', value: 1000 },
      ...Array.from({ length: 13 }, (_, i) => ({ name: `S${i + 1}`, value: 1 })),
    ];
    render(<CanvasPieChart data={data} label="bounded pie" otherLabel="Other" />);
    const r = draws()[0]!;
    const texts = r.calls.filter((c) => c.method === 'fillText').map((c) => String(c.args[0]));
    // 14 slices are cut to the 12-slice cap: the policy keeps max - 1 (11)
    // and aggregates the tail - ten 1s kept, the last three merged into
    // Other (value 3), which is painted as its own slice.
    expect(screen.getByText('Other: 3')).toBeInTheDocument();
    // No formatter: the centre prints the raw total rather than an empty ring.
    expect(texts).toContain('Total');
    expect(texts).toContain('1013');
    // The small slices are under 5%, so neither percentage label is drawn for
    // them - the pct guard takes its false arm instead of painting '0%'.
    const pctTexts = texts.filter((t) => t.endsWith('%'));
    // The chart repaints (mount effect + deps effect), so the count is not
    // the assertion: only the dominant slice is labelled at all, in any pass.
    expect(pctTexts.length).toBeGreaterThan(0);
    expect(new Set(pctTexts)).toEqual(new Set(['99%']));
  });
});
