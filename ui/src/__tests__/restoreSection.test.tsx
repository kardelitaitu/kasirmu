/**
 * RestoreSection — the RESTORE TAB'S UNAVAILABLE BRANCH.
 *
 * This branch is reached by two DIFFERENT situations that used to share one
 * sentence, and the sentence was only true of one of them:
 *
 *   - a desktop with no session      -> restore commands exist, are just locked
 *   - the Android tablet shell       -> restore commands are NOT REGISTERED AT ALL
 *
 * The old copy told both to "run the kasir.mu CLI restore command", which is
 * correct on a desktop (kasirmu-cli is a workspace member with an `oz restore`
 * subcommand) and impossible on the tablet: kasirmu-cli is not a dependency of
 * apps/mobile-tauri, so the device cannot run the tool it would be naming.
 * A dead end dressed as guidance is worse than no guidance.
 *
 * The two assertions below are deliberately KEY-based rather than copy-based:
 * the point is WHICH message the shell selects, not its wording.
 */

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { render, screen } from '@testing-library/react';
import { isTabletShell } from '@/utils/shellKind';
import { RestoreSection } from '@/features/settings/components/RestoreSection';
import type { RestoreState } from '@/features/settings/hooks/useRestore';
import type { RestoreCandidate } from '@/api/data';

vi.mock('@/utils/shellKind', () => ({
  isTabletShell: vi.fn().mockReturnValue(false),
}));

// Renders the KEY, so an assertion names the message instead of a translation.
// The key goes in a <span> rather than a bare fragment: a bare text node lands
// in the same div as the title's, and getByText then sees one merged string
// ("data-mgmt-restore-titledata-mgmt-restore-...") that matches neither id.
vi.mock('@fluent/react', () => ({
  Localized: ({ id }: { id: string }) => <span>{id}</span>,
  useLocalization: () => ({ l10n: { getString: (id: string) => id } }),
}));

const idleRestore: RestoreState = {
  candidates: undefined,
  loading: false,
  status: undefined,
  submitting: false,
  confirming: null,
  confirmName: '',
};

const noop = () => {};

function renderUnavailable() {
  return render(
    <RestoreSection
      restore={idleRestore}
      isAvailable={false}
      onRefresh={noop}
      onStartConfirm={(_candidate: RestoreCandidate) => {}}
      onCancelConfirm={noop}
      onConfirmNameChange={noop}
      onSubmit={noop}
    />,
  );
}

beforeEach(() => {
  vi.mocked(isTabletShell).mockReturnValue(false);
});

describe('RestoreSection, unavailable branch', () => {
  it('tells a tablet that restoring needs a desktop, and never names the CLI', () => {
    vi.mocked(isTabletShell).mockReturnValue(true);
    renderUnavailable();

    expect(screen.getByText('data-mgmt-restore-tablet-unavailable')).toBeInTheDocument();
    // The load-bearing negative: the desktop-only instruction must NOT appear
    // here, because the device cannot act on it.
    expect(screen.queryByText('data-mgmt-restore-cli-hint')).not.toBeInTheDocument();
  });

  it('keeps the CLI hint on a desktop that has simply not unlocked the surface', () => {
    renderUnavailable();

    expect(screen.getByText('data-mgmt-restore-cli-hint')).toBeInTheDocument();
    expect(screen.queryByText('data-mgmt-restore-tablet-unavailable')).not.toBeInTheDocument();
  });
});
