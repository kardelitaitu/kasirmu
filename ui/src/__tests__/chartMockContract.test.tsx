/**
 * The global chart mocks must cover `echarts-for-react/lib/core`, not only the
 * full-bundle entry point.
 *
 * Round 82 (`UI-MINIMAL-CHART-MOCK-UNHANDLED-01`, `b704a9631`): every analytics
 * chart imports `echarts-for-react/lib/core` and passes the namespace from
 * `echarts/core`, which `ui/src/test-setup.ts` mocks. With no mock for the
 * wrapper itself, the real `EChartsReactCore` ran against the mocked namespace
 * and threw twice per full run — `No "getInstanceByDom" export` on update and
 * `No "dispose" export` on unmount. The summary still said all 854 files
 * passed; the run exited 1 anyway, so the suite's verdict depended on timing.
 *
 * This pins the fix from the render side: mount a real chart component, prove
 * the placeholder is what renders (so the wrapper is the mock), and unmount it
 * inside the test so a regression throws here instead of leaking an unhandled
 * error into whichever file happens to be running.
 */
import { describe, it, expect } from 'vitest';
import { render, screen } from '@testing-library/react';
import { PaymentMixChart } from '@/features/analytics/charts/PaymentMixChart';

describe('chart mocks', () => {
  it('renders the placeholder through the minimal-bundle wrapper and unmounts cleanly', () => {
    const { unmount } = render(
      <PaymentMixChart
        segs={[
          { key: 'cash', name: 'Cash', pct: 60 },
          { key: 'card', name: 'Card', pct: 40 },
        ]}
        pcts={[60, 40]}
        getString={(id) => id}
      />,
    );
    expect(screen.getAllByTestId('echarts-mock').length).toBeGreaterThan(0);
    // The unmount is the regression surface: the real wrapper calls
    // `echarts.dispose(ele)` there, which the mock must satisfy.
    expect(() => unmount()).not.toThrow();
  });
});
