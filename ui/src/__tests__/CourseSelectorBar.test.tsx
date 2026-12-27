import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/react';
import { withFluent, withFluentLocale } from '@/i18n/test-utils';
import salesFtl from '@/locales/sales.ftl?raw';
import salesIdFtl from '@/locales/sales.id.ftl?raw';
import { CourseSelectorBar } from '@/features/sales/components/CourseSelectorBar';
import {
  COURSES,
  type CartLine,
  type CourseId,
  type LineId,
  type Sku,
} from '@/types/domain';

// ── CourseSelectorBar behavioural tests ──────────────────────────────
//
// Closes the disclosure gap left by the five "Course firing bar" cases in
// PosScreen.integration.test.tsx (~L1906-1929), which are expect(true) stubs
// whose prose claims component coverage that did not exist anywhere.
//
// Harness mirrors the repo pattern (see RetailFnBar.test.tsx): withFluent /
// withFluentLocale build a real FluentBundle from the production sales.ftl
// bundles; no store mocking — the component is presentational.

let lineSeq = 0;

/** Minimal CartLine fixture; branded ids are fakes cast at the boundary. */
function makeLine(opts: {
  courseId?: CourseId;
  coursingStatus?: CartLine['coursingStatus'];
}): CartLine {
  lineSeq += 1;
  return {
    id: `line-${lineSeq}` as LineId,
    sku: `SKU-${lineSeq}` as Sku,
    qty: 1,
    unit_price: { minor_units: 15000, currency: 'IDR' },
    ...(opts.courseId !== undefined ? { courseId: opts.courseId } : {}),
    ...(opts.coursingStatus !== undefined
      ? { coursingStatus: opts.coursingStatus }
      : {}),
  };
}

const held = (courseId: CourseId) =>
  makeLine({ courseId, coursingStatus: 'hold' });

function renderBar(lines: CartLine[]) {
  const fireCourse = vi.fn();
  const fireAllCourses = vi.fn();
  const result = render(
    withFluent(
      <CourseSelectorBar
        lines={lines}
        fireCourse={fireCourse}
        fireAllCourses={fireAllCourses}
      />,
      salesFtl,
    ),
  );
  return { ...result, fireCourse, fireAllCourses };
}

function renderBarId(lines: CartLine[]) {
  const fireCourse = vi.fn();
  const fireAllCourses = vi.fn();
  const result = render(
    withFluentLocale(
      'id',
      <CourseSelectorBar
        lines={lines}
        fireCourse={fireCourse}
        fireAllCourses={fireAllCourses}
      />,
      salesIdFtl,
    ),
  );
  return { ...result, fireCourse, fireAllCourses };
}

const allHeld = () => COURSES.map((c) => held(c.id));

describe('CourseSelectorBar', () => {
  // ── Fire All must not offer an action no per-course button can ─────────
  //
  // The two gates in CourseSelectorBar do not agree:
  //
  //   per-course  : `l.courseId === course.id && l.coursingStatus === 'hold'`  (:24-26)
  //   Fire All    : `l.coursingStatus === 'hold'`                              (:40-41)
  //
  // Fire All is therefore BROADER: a line on hold with NO course would raise the
  // Fire All control while no per-course button could ever show it. The team has
  // already paid for this shape once — `assignCourse`'s own doc says clearing a
  // course "must drop `coursingStatus` as well: a status left at 'hold' on a line
  // with no course keeps the 'Fire All' button alive and inflates its count"
  // (usePosState.ts:224-227) — and `courseFiring.test.ts` pins that clearing
  // drops both fields.
  //
  // So the state is unreachable THROUGH THE UI, and this case is not reporting a
  // live bug. What it does is make the invariant explicit at the component that
  // depends on it: if the two gates ever diverge on a REACHABLE state, this fails
  // rather than shipping a control that fires nothing.
  it('offers no Fire All for a hold line that has no course', () => {
    // The unreachable-but-legal state, constructed directly: a hold with no course.
    renderBar([makeLine({ coursingStatus: 'hold' })]);

    expect(
      screen.queryByTestId('fire-all-courses'),
      'Fire All is gated on coursingStatus alone, so a course-less hold raises it — '
      + 'and no per-course button can fire that line',
    ).toBeNull();
    expect(screen.queryAllByTestId(/^fire-course-/)).toHaveLength(0);
  });

  it('renders no fire controls when no line is on hold', () => {
    const { container } = renderBar([
      makeLine({ courseId: 'main', coursingStatus: 'fired' }),
      makeLine({}),
    ]);

    expect(screen.queryByTestId('fire-all-courses')).toBeNull();
    expect(container.querySelectorAll('.pos-cart-course-btn')).toHaveLength(0);
    // Behaviour note (deviation from the stub prose): the component does NOT
    // return null for the whole bar. CourseSelectorBar.tsx:20 renders
    // div.pos-cart-course-bar unconditionally; the null at :25 is per-course
    // inside the map. The parent gate is PosScreen.tsx:993
    // (lines.length > 0 && workspace), not hold status — so an all-fired cart
    // shows an empty bar, which is what this pins.
    const bar = container.querySelector('.pos-cart-course-bar');
    expect(bar).not.toBeNull();
    expect(bar!.querySelectorAll('button')).toHaveLength(0);
  });

  it('renders exactly one fire-course button per course in COURSES plus Fire-All when every course is on hold', () => {
    const { container } = renderBar(allHeld());

    // One button per course, keyed by the COURSES constant, in COURSES order.
    const courseButtons = Array.from(
      container.querySelectorAll<HTMLButtonElement>(
        '[data-testid^="fire-course-"]',
      ),
    );
    expect(courseButtons).toHaveLength(COURSES.length);
    expect(courseButtons.map((b) => b.dataset['testid'])).toEqual(
      COURSES.map((c) => `fire-course-${c.id}`),
    );
    for (const course of COURSES) {
      const btn = screen.getByTestId(`fire-course-${course.id}`);
      expect(btn.className).toContain('pos-cart-course-btn');
      expect(btn.textContent).toContain(course.label);
      // one held line for this course -> count badge shows 1
      expect(btn.textContent).toContain('1');
    }

    // The Fire-All control is present alongside the per-course controls.
    expect(screen.getByTestId('fire-all-courses')).toBeTruthy();
  });

  it('only courses with a hold get a button; fired/unassigned lines are excluded and holds aggregate', () => {
    const { container } = renderBar([
      held('main'),
      held('main'),
      makeLine({ courseId: 'dessert', coursingStatus: 'fired' }),
      makeLine({ courseId: 'beverage' }),
    ]);

    expect(screen.queryByTestId('fire-course-dessert')).toBeNull();
    expect(screen.queryByTestId('fire-course-beverage')).toBeNull();
    expect(
      container.querySelectorAll('[data-testid^="fire-course-"]'),
    ).toHaveLength(1);
    // two held lines for main -> hold count badge shows 2
    expect(screen.getByTestId('fire-course-main').textContent).toContain('2');
    expect(screen.getByTestId('fire-all-courses')).toBeTruthy();
  });

  it('clicking a per-course control fires only that course id', () => {
    const { fireCourse, fireAllCourses } = renderBar(allHeld());

    fireEvent.click(screen.getByTestId('fire-course-dessert'));

    expect(fireCourse).toHaveBeenCalledTimes(1);
    expect(fireCourse).toHaveBeenCalledWith('dessert');
    expect(fireAllCourses).not.toHaveBeenCalled();
  });

  it('clicking Fire-All calls the fire-all callback exactly once and no per-course callback', () => {
    const { fireCourse, fireAllCourses } = renderBar(allHeld());

    fireEvent.click(screen.getByTestId('fire-all-courses'));

    expect(fireAllCourses).toHaveBeenCalledTimes(1);
    expect(fireCourse).not.toHaveBeenCalled();
  });

  it('per-course accessible name comes from the pos-cart-course-fire-aria bundle message and differs per course', () => {
    const { container } = renderBarId(allHeld());

    // The en fallback in the component is `Fire ${label} (${count} items)`;
    // the id bundle message is "Kirim { $label } ({ $count } item)". Matching
    // the id translation proves getString() sourced the name from the l10n
    // key pos-cart-course-fire-aria, not the hardcoded fallback.
    const labels = COURSES.map((course) => {
      const btn = screen.getByTestId(`fire-course-${course.id}`);
      expect(btn.getAttribute('aria-label')).toBe(
        `Kirim ${course.label} (1 item)`,
      );
      return btn.getAttribute('aria-label');
    });
    expect(new Set(labels).size).toBe(COURSES.length);
    expect(container).toBeTruthy();
  });
});

// ── The three gates and hideWhenEmpty (the 2026-10-19 move out of CartPanel) ──
//
// The conditions lived in CartPanel's wrapper before this extraction, so the
// component's own suite only ever passed the shape that renders the bar: a
// non-empty cart, no workspace prop, no courseFiring switch. Each gate is now
// one line from the markup it gates, so hold every input at its permissive
// value and vary exactly one.
describe('CourseSelectorBar — the bar gates themselves', () => {
  const bar = (props: Partial<Parameters<typeof CourseSelectorBar>[0]>) =>
    render(
      withFluent(
        <CourseSelectorBar lines={[]} fireCourse={vi.fn()} fireAllCourses={vi.fn()} {...props} />,
        salesFtl,
      ),
    );

  it('renders nothing for an empty cart', () => {
    const { container } = bar({ lines: [] });
    expect(container.querySelector('.pos-cart-course-bar')).toBeNull();
  });

  it('renders nothing off the restaurant workspace', () => {
    const { container } = bar({ lines: allHeld(), activeWorkspace: 'retail-pos' });
    expect(container.querySelector('.pos-cart-course-bar')).toBeNull();
  });

  it('stays permissive when no workspace is supplied at all', () => {
    const { container } = bar({ lines: allHeld() });
    expect(container.querySelector('.pos-cart-course-bar')).not.toBeNull();
  });

  it('hides only when course firing is EXPLICITLY off', () => {
    const off = bar({ lines: allHeld(), courseFiringEnabled: false });
    expect(off.container.querySelector('.pos-cart-course-bar')).toBeNull();
    off.unmount();

    const unset = bar({ lines: allHeld(), courseFiringEnabled: null });
    expect(unset.container.querySelector('.pos-cart-course-bar')).not.toBeNull();
  });

  it('hideWhenEmpty drops an all-fired cart but keeps a cart with a hold', () => {
    const fired = bar({ lines: [makeLine({ courseId: 'main', coursingStatus: 'fired' })], hideWhenEmpty: true });
    expect(fired.container.querySelector('.pos-cart-course-bar')).toBeNull();
    fired.unmount();

    const heldBar = bar({ lines: [held('main')], hideWhenEmpty: true });
    expect(heldBar.container.querySelector('.pos-cart-course-bar')).not.toBeNull();
    heldBar.unmount();

    // The bare component keeps its documented all-fired empty bar (opt-in only).
    const bare = bar({ lines: [makeLine({ courseId: 'main', coursingStatus: 'fired' })] });
    expect(bare.container.querySelector('.pos-cart-course-bar')).not.toBeNull();
  });
});

