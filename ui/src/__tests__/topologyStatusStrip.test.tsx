import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/react';
import { withFluent } from '@/i18n/test-utils';
import { TopologyStatusStrip } from '@/features/locations/topologyStatusStrip';
import type { TopologyStatusStripProps } from '@/features/locations/topologyStatusStrip';
import type { TopologyValidationError } from '@/features/locations/topologyContract';
import type { TopologyDiffSummary } from '@/features/locations/topologyDiff';
import multiStoreFtl from '@/locales/multi-location.ftl?raw';

//! The status strip is the only overlay piece over the canvas that had no suite
//! of its own: the editor suite reaches the pieces by class but never fires a
//! mousedown at them, so all three stopPropagation guards were dark. A missed
//! guard is not cosmetic — the canvas listens for mousedown to start a marquee
//! or pan, so a click on the tier notice would drag the graph instead of being
//! inert.
//!
//! Props-only component: no hooks, no state, so the l10n prop is a plain stub
//! and the Localized elements resolve against the real multi-location catalogue.

const l10n = {
  getString: (id: string, args?: Record<string, unknown>) => (args ? `${id}:${JSON.stringify(args)}` : id),
} as TopologyStatusStripProps['l10n'];

const defaults: TopologyStatusStripProps = {
  bannerGraphLevel: [],
  warehouseTierAllowed: true,
  hasCapacityMetadata: true,
  caps: null,
  warehouseCount: 0,
  dirtySummary: null,
  topologyRevision: 3,
  l10n,
};

/** Mount with a body-level mousedown spy standing in for the canvas: the real
 *  canvas listener sits above the React root, so anything that reaches the body
 *  also reaches the canvas and would start a marquee/pan. */
async function renderStrip(props: Partial<TopologyStatusStripProps> = {}) {
  const onCanvasMouseDown = vi.fn();
  document.body.addEventListener('mousedown', onCanvasMouseDown);
  const utils = render(withFluent(<TopologyStatusStrip {...defaults} {...props} />, multiStoreFtl));
  return {
    ...utils,
    onCanvasMouseDown,
    release: () => document.body.removeEventListener('mousedown', onCanvasMouseDown),
  };
}

describe('TopologyStatusStrip — the canvas mousedown guards', () => {
  it('keeps a mousedown on the validation banner off the canvas', async () => {
    const { onCanvasMouseDown, release } = await renderStrip({
      bannerGraphLevel: [{ code: 'cycle-detected', messageId: 'topology-validation-wire-cyclic', wireId: 'w1' } as TopologyValidationError],
    });
    try {
      const banner = document.querySelector('.topology-validation-banner');
      expect(banner).not.toBeNull();
      fireEvent.mouseDown(banner!);

      expect(onCanvasMouseDown).not.toHaveBeenCalled();
    } finally {
      release();
    }
  });

  it('keeps a mousedown on the tier-capacity notice off the canvas', async () => {
    const { onCanvasMouseDown, release } = await renderStrip({
      warehouseTierAllowed: false,
      hasCapacityMetadata: true,
    });
    try {
      const notice = document.querySelector('.topology-tier-notice');
      expect(notice).not.toBeNull();
      expect(screen.getByRole('status')).toBe(notice);
      fireEvent.mouseDown(notice!);

      expect(onCanvasMouseDown).not.toHaveBeenCalled();
    } finally {
      release();
    }
  });

  it('keeps a mousedown on the unsaved-changes chip off the canvas', async () => {
    const { onCanvasMouseDown, release } = await renderStrip({
      dirtySummary: { created: 1, updated: 2, archived: 0, typeChanged: 0 } as TopologyDiffSummary,
    });
    try {
      const chip = document.querySelector('.topology-dirty-chip');
      expect(chip).not.toBeNull();
      fireEvent.mouseDown(chip!);

      expect(onCanvasMouseDown).not.toHaveBeenCalled();
    } finally {
      release();
    }
  });

  it('renders no tier notice when the plan allows capacity numbers', async () => {
    await renderStrip({ warehouseTierAllowed: true, hasCapacityMetadata: true });
    expect(document.querySelector('.topology-tier-notice')).toBeNull();
  });
});
