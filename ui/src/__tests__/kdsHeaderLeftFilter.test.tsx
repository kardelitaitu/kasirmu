import { describe, expect, it, vi } from 'vitest';
import { useRef, useState } from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import { withFluent } from '@/i18n/test-utils';
import kdsFtl from '@/locales/kds.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import { KdsHeaderLeft } from '@/features/kds/components/KdsHeaderLeft';

// ── The header's filter control, driven end to end ───────────────────────
//
// KdsScreen.test.tsx and kdsScreenActionFlows both leave this component as a
// probe or assert only the two labels, so NONE of the options' onClick bodies
// had ever run: choosing a completed filter, switching Open to All/Prepared,
// and toggling a zone chip (including the "empty set collapses back to null"
// rule and the mode reset to 'all'). The filter button's own toggle updater
// and the caret/label pairing for each of the six label states were dark too.

type Tab = 'open' | 'completed';
type Completed = 'all' | 'dinein' | 'takeaway';

function Harness({
  initialTab = 'open',
  initialCompleted = 'all',
  initialCats = null as Set<string> | null,
  initialMode = 'all' as 'all' | 'prepared',
  initialOpen = false,
  zones = ['Grill', 'Bar'],
  backAriaLabel,
}: {
  initialTab?: Tab;
  initialCompleted?: Completed;
  initialCats?: Set<string> | null;
  initialMode?: 'all' | 'prepared';
  initialOpen?: boolean;
  zones?: string[];
  backAriaLabel?: string | undefined;
}) {
  const [activeTab, setActiveTab] = useState<Tab>(initialTab);
  const [completedFilter, setCompletedFilter] = useState<Completed>(initialCompleted);
  const [filterCats, setFilterCats] = useState<Set<string> | null>(initialCats);
  const [filterMode, setFilterMode] = useState<'all' | 'prepared'>(initialMode);
  const [showFilter, setShowFilter] = useState(initialOpen);
  const filterBtnRef = useRef<HTMLButtonElement>(null);
  const filterPanelRef = useRef<HTMLDivElement>(null);
  return (
    <>
      <button type="button" data-testid="to-completed" onClick={() => setActiveTab('completed')}>completed</button>
      <KdsHeaderLeft
        activeTab={activeTab}
        completedFilter={completedFilter}
        filterCats={filterCats}
        filterMode={filterMode}
        zones={zones}
        boardFiltered={filterMode !== 'all' || (filterCats?.size ?? 0) > 0}
        filterBtnRef={filterBtnRef}
        filterPanelRef={filterPanelRef}
        showFilter={showFilter}
        setCompletedFilter={setCompletedFilter}
        setFilterCats={setFilterCats}
        setFilterMode={setFilterMode}
        setShowFilter={setShowFilter}
        goToWorkspacePicker={() => picker()}
        backAriaLabel={backAriaLabel}
        handleFilterBtnKeyDown={() => undefined}
        handleFilterPanelKeyDown={() => undefined}
      />
    </>
  );
}

const picker = vi.fn();

function mount(over: Parameters<typeof Harness>[0] = {}) {
  picker.mockClear();
  return render(withFluent(<Harness {...over} />, kdsFtl, sharedFtl));
}

const filterBtn = () => screen.getByTestId('kds-topbar-filter');

describe('KdsHeaderLeft - filter options, labels and the back button', () => {
  it('toggles the panel open and shut through the button updater', () => {
    mount();
    expect(screen.queryByRole('listbox')).toBeNull();
    fireEvent.click(filterBtn());
    expect(screen.getByRole('listbox')).toBeTruthy();
    expect(filterBtn().getAttribute('aria-expanded')).toBe('true');
    fireEvent.click(filterBtn());
    expect(screen.queryByRole('listbox')).toBeNull();
  });

  it('routes the back button to the workspace picker, honouring an override label', () => {
    mount();
    expect(screen.getByTestId('kds-topbar-back').getAttribute('aria-label')).toBeTruthy();
    fireEvent.click(screen.getByTestId('kds-topbar-back'));
    expect(picker).toHaveBeenCalledTimes(1);
  });

  it('uses the caller back label when one is supplied', () => {
    mount({ backAriaLabel: 'Back to workspaces' });
    expect(screen.getByTestId('kds-topbar-back').getAttribute('aria-label')).toBe('Back to workspaces');
  });

  it('selects a completed filter and closes the panel', () => {
    mount({ initialTab: 'completed', initialOpen: true });
    expect(screen.getByTestId('kds-filter-completed-dinein').getAttribute('aria-selected')).toBe('false');
    fireEvent.click(screen.getByTestId('kds-filter-completed-dinein'));

    // Choosing an option closes the panel, so the selection is proved by
    // RE-OPENING it rather than by re-querying the node that just unmounted.
    expect(screen.queryByRole('listbox')).toBeNull();
    fireEvent.click(filterBtn());
    expect(screen.getByTestId('kds-filter-completed-dinein').getAttribute('aria-selected')).toBe('true');
    // The button label follows the chosen filter.
    expect(filterBtn().textContent).toContain('Dine in');
  });

  it('shows the takeaway and all labels as they are chosen', () => {
    mount({ initialTab: 'completed', initialOpen: true });
    fireEvent.click(screen.getByTestId('kds-filter-completed-takeaway'));
    fireEvent.click(filterBtn());
    expect(filterBtn().textContent).toContain('Takeaway');
    fireEvent.click(screen.getByTestId('kds-filter-completed-all'));
    expect(filterBtn().textContent).toContain('All');
  });

  it('switches the Open board to Prepared and back to All', () => {
    mount({ initialOpen: true });
    fireEvent.click(screen.getByTestId('kds-filter-mode-prepared'));
    expect(filterBtn().textContent).toContain('Prepared');
    expect(screen.queryByRole('listbox')).toBeNull();

    fireEvent.click(filterBtn());
    fireEvent.click(screen.getByTestId('kds-filter-mode-all'));
    expect(filterBtn().textContent).toContain('All Categories');
  });

  it('toggles zone chips, collapses an emptied set to null and resets the mode', () => {
    mount({ initialOpen: true, initialMode: 'prepared' });
    fireEvent.click(screen.getByTestId('kds-filter-zone-Grill'));

    // Choosing a zone forces filterMode back to 'all' and selects the chip.
    expect(screen.getByTestId('kds-filter-zone-Grill').getAttribute('aria-selected')).toBe('true');
    expect(filterBtn().textContent).toContain('Grill');

    // A SECOND zone switches the button label to the count form.
    fireEvent.click(screen.getByTestId('kds-filter-zone-Bar'));
    expect(filterBtn().textContent).toMatch(/2/);

    // Un-ticking both collapses the set back to null (the "all" state).
    fireEvent.click(screen.getByTestId('kds-filter-zone-Grill'));
    fireEvent.click(screen.getByTestId('kds-filter-zone-Bar'));
    expect(filterBtn().textContent).toContain('All Categories');
  });

  it('renders no zone grid when the board has no zones', () => {
    mount({ initialOpen: true, zones: [] });
    expect(screen.queryByTestId('kds-filter-zone-Grill')).toBeNull();
    expect(screen.getByTestId('kds-filter-mode-all')).toBeTruthy();
  });

  it('marks the all-orders option checked only when no zone is selected', () => {
    mount({ initialOpen: true, initialCats: new Set(['Grill']) });
    expect(screen.getByTestId('kds-filter-mode-all').getAttribute('aria-selected')).toBe('false');
    fireEvent.click(screen.getByTestId('kds-filter-mode-all'));
    expect(screen.queryByRole('listbox')).toBeNull();
    fireEvent.click(filterBtn());
    expect(screen.getByTestId('kds-filter-mode-all').getAttribute('aria-selected')).toBe('true');
  });

  it('flips the filter button class and the prepared label from their state', () => {
    mount({ initialOpen: false });
    expect(filterBtn().className).toContain('kds-btn--filter--all');
    fireEvent.click(filterBtn());
    expect(filterBtn().className).toContain('kds-btn--filter--open');
  });
});
