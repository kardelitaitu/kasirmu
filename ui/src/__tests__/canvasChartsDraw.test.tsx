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
      set() {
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
