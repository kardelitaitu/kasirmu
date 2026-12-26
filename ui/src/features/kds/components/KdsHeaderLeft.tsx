/**
 * KdsHeaderLeft — the left column of the KDS header: the screen title and
 * workspace-picker button, the filter control with its popover panel, and the
 * prepared/category filter chips.
 *
 * Extracted verbatim from KdsScreen.tsx:718-855 AS OF 7d0dc4d60^ by KDS merged-lane slice 2.
 * The moved block is byte-identical to that range: it is the sed output with a
 * component wrapper around it, so no string, class, aria attribute or svg path
 * was retyped. Unlike the notice banners, no handler needed converting to a
 * prop closure — every callback here already exists in the screen and is
 * passed through under its own name, which is why the props below are named
 * setShowFilter/setFilterCats rather than on*.
 *
 * PRESENTATIONAL ONLY — it owns no state and touches no IPC. The filter state
 * lives in KdsScreen (useState at :118-121) because renderContent() and the
 * ticket fetch both read it; this component only receives it. Nothing in the
 * moved range referenced sessionToken, updateKdsStatusScoped, retryPending or
 * speak(), so no closure had to stay behind.
 *
 * The two keyboard handlers are passed in rather than moved: they belong to the
 * keyboard slice (plan slice 2, hooks/useKdsKeyboardShortcuts.ts) and taking
 * them here would have pulled that work into this commit.
 *
 * REGISTERED in __tests__/screenExtraction.test.ts under the KdsScreen entry's
 * additionalTsx: the classes used here are styled by kds/KdsScreen.css, which
 * that entry already lists, and without the entry the guard reads them as dead.
 */
import { Localized, useLocalization } from '@fluent/react';
import type { Dispatch, KeyboardEvent, RefObject, SetStateAction } from 'react';
import { requiredLocalized } from '@/components';

export interface KdsHeaderLeftProps {
  activeTab: 'open' | 'completed';
  completedFilter: 'all' | 'dinein' | 'takeaway';
  filterCats: Set<string> | null;
  filterMode: 'all' | 'prepared';
  zones: string[];
  boardFiltered: boolean;
  filterBtnRef: RefObject<HTMLButtonElement | null>;
  filterPanelRef: RefObject<HTMLDivElement | null>;
  showFilter: boolean;
  setCompletedFilter: (f: 'all' | 'dinein' | 'takeaway') => void;
  setFilterCats: Dispatch<SetStateAction<Set<string> | null>>;
  setFilterMode: (m: 'all' | 'prepared') => void;
  setShowFilter: Dispatch<SetStateAction<boolean>>;
  goToWorkspacePicker: () => void;
  backAriaLabel?: string | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  handleFilterBtnKeyDown: (e: KeyboardEvent) => void;
  handleFilterPanelKeyDown: (e: KeyboardEvent) => void;
}

type CompletedFilterLabelProps = Pick<KdsHeaderLeftProps, 'completedFilter'>;

const CompletedFilterLabel = ({ completedFilter }: CompletedFilterLabelProps) => (
  <>
    {completedFilter === 'dinein' ? (
      <Localized id="kds-filter-dinein"><span>Dine in</span></Localized>
    ) : completedFilter === 'takeaway' ? (
      <Localized id="kds-filter-takeaway"><span>Takeaway</span></Localized>
    ) : (
      <Localized id="kds-filter-completed-all"><span>All</span></Localized>
    )}
  </>
);

type OpenFilterLabelProps = Pick<KdsHeaderLeftProps, 'filterMode' | 'filterCats'>;

const OpenFilterLabel = ({ filterMode, filterCats }: OpenFilterLabelProps) => {
  const { l10n } = useLocalization();
  return (
    <>
      {filterMode === 'prepared' ? (
        <Localized id="kds-filter-prepared"><span>Prepared</span></Localized>
      ) : filterCats && filterCats.size > 0 ? (
        filterCats.size === 1 ? (
          [...filterCats][0]
        ) : (
          requiredLocalized(l10n, 'kds-filter-selected', { count: filterCats.size })
        )
      ) : (
        <Localized id="kds-filter-all"><span>All Categories</span></Localized>
      )}
    </>
  );
};

type KdsFilterButtonLabelProps = Pick<
  KdsHeaderLeftProps,
  'activeTab' | 'completedFilter' | 'filterMode' | 'filterCats'
>;

const KdsFilterButtonLabel = (props: KdsFilterButtonLabelProps) => (
  <span>
    {props.activeTab === 'completed' ? (
      <CompletedFilterLabel completedFilter={props.completedFilter} />
    ) : (
      <OpenFilterLabel filterMode={props.filterMode} filterCats={props.filterCats} />
    )}
  </span>
);

type KdsFilterButtonProps = Pick<
  KdsHeaderLeftProps,
  | 'activeTab'
  | 'completedFilter'
  | 'filterCats'
  | 'filterMode'
  | 'boardFiltered'
  | 'filterBtnRef'
  | 'showFilter'
  | 'setShowFilter'
  | 'handleFilterBtnKeyDown'
>;

const KdsFilterButton = (props: KdsFilterButtonProps) => (
  <button
    ref={props.filterBtnRef}
    className={`kds-btn kds-btn--filter${!props.boardFiltered ? ' kds-btn--filter--all' : ' kds-btn--filter--active'}${props.showFilter ? ' kds-btn--filter--open' : ''}`}
    onClick={() => props.setShowFilter((prev) => !prev)}
    onKeyDown={props.handleFilterBtnKeyDown}
    aria-haspopup="listbox"
    aria-expanded={props.showFilter}
    data-testid="kds-topbar-filter"
  >
    <KdsFilterButtonLabel
      activeTab={props.activeTab}
      completedFilter={props.completedFilter}
      filterMode={props.filterMode}
      filterCats={props.filterCats}
    />
    <span className="caret" aria-hidden="true">
      <svg viewBox="0 0 24 24" fill="currentColor"><path d="M6 9h12l-6 7z" /></svg>
    </span>
  </button>
);

interface CompletedFilterOptionProps {
  value: 'all' | 'dinein' | 'takeaway';
  completedFilter: 'all' | 'dinein' | 'takeaway';
  labelId: string;
  labelFallback: string;
  testId: string;
  setCompletedFilter: (filter: 'all' | 'dinein' | 'takeaway') => void;
  setShowFilter: Dispatch<SetStateAction<boolean>>;
}

const CompletedFilterOption = (props: CompletedFilterOptionProps) => (
  <button
    className={`kds-filter-option${props.completedFilter === props.value ? ' checked' : ''}`}
    role="option"
    aria-selected={props.completedFilter === props.value}
    onClick={() => { props.setCompletedFilter(props.value); props.setShowFilter(false); }}
    data-testid={props.testId}
  >
    <Localized id={props.labelId}>{props.labelFallback}</Localized>
  </button>
);

type CompletedFilterModesProps = Pick<
  KdsHeaderLeftProps,
  'completedFilter' | 'setCompletedFilter' | 'setShowFilter'
>;

const CompletedFilterModes = (props: CompletedFilterModesProps) => (
  <div className="kds-filter-modes no-sep">
    <CompletedFilterOption
      value="all"
      completedFilter={props.completedFilter}
      labelId="kds-filter-completed-all"
      labelFallback="All"
      testId="kds-filter-completed-all"
      setCompletedFilter={props.setCompletedFilter}
      setShowFilter={props.setShowFilter}
    />
    <CompletedFilterOption
      value="dinein"
      completedFilter={props.completedFilter}
      labelId="kds-filter-dinein"
      labelFallback="Dine in"
      testId="kds-filter-completed-dinein"
      setCompletedFilter={props.setCompletedFilter}
      setShowFilter={props.setShowFilter}
    />
    <CompletedFilterOption
      value="takeaway"
      completedFilter={props.completedFilter}
      labelId="kds-filter-takeaway"
      labelFallback="Takeaway"
      testId="kds-filter-completed-takeaway"
      setCompletedFilter={props.setCompletedFilter}
      setShowFilter={props.setShowFilter}
    />
  </div>
);

type OpenFilterModesProps = Pick<
  KdsHeaderLeftProps,
  'filterMode' | 'filterCats' | 'setFilterMode' | 'setFilterCats' | 'setShowFilter'
>;

const AllOrdersFilterOption = (props: OpenFilterModesProps) => {
  const checked = props.filterMode === 'all' && (!props.filterCats || props.filterCats.size === 0);
  return (
    <button
      className={`kds-filter-option${checked ? ' checked' : ''}`}
      role="option"
      aria-selected={checked}
      onClick={() => { props.setFilterMode('all'); props.setFilterCats(null); props.setShowFilter(false); }}
      data-testid="kds-filter-mode-all"
    >
      <Localized id="kds-filter-all">All orders</Localized>
    </button>
  );
};

const PreparedFilterOption = (props: OpenFilterModesProps) => (
  <button
    className={`kds-filter-option${props.filterMode === 'prepared' ? ' checked' : ''}`}
    role="option"
    aria-selected={props.filterMode === 'prepared'}
    onClick={() => { props.setFilterMode('prepared'); props.setFilterCats(null); props.setShowFilter(false); }}
    data-testid="kds-filter-mode-prepared"
  >
    <Localized id="kds-filter-prepared">Prepared</Localized>
  </button>
);

type KdsFilterZonesProps = Pick<
  KdsHeaderLeftProps,
  'zones' | 'filterCats' | 'setFilterMode' | 'setFilterCats'
>;

const KdsFilterZones = (props: KdsFilterZonesProps) => (
  <>
    {props.zones.length > 0 && (
      <div className="kds-filter-grid">
        {props.zones.map((zone) => (
          <button
            key={zone}
            className={`kds-filter-option${props.filterCats?.has(zone) ? ' checked' : ''}`}
            role="option"
            aria-selected={props.filterCats?.has(zone) ?? false}
            onClick={() => {
              props.setFilterMode('all');
              props.setFilterCats((prev) => {
                const next = new Set(prev ?? []);
                if (next.has(zone)) next.delete(zone); else next.add(zone);
                return next.size === 0 ? null : next;
              });
            }}
            data-testid={`kds-filter-zone-${zone}`}
          >
            <span>{zone}</span>
          </button>
        ))}
      </div>
    )}
  </>
);

const OpenFilterModes = (props: OpenFilterModesProps & KdsFilterZonesProps) => (
  <>
    <div className="kds-filter-modes">
      <AllOrdersFilterOption {...props} />
      <PreparedFilterOption {...props} />
    </div>
    <KdsFilterZones
      zones={props.zones}
      filterCats={props.filterCats}
      setFilterMode={props.setFilterMode}
      setFilterCats={props.setFilterCats}
    />
  </>
);

type KdsFilterPanelProps = Pick<
  KdsHeaderLeftProps,
  | 'activeTab'
  | 'completedFilter'
  | 'filterCats'
  | 'filterMode'
  | 'zones'
  | 'filterPanelRef'
  | 'showFilter'
  | 'setCompletedFilter'
  | 'setFilterCats'
  | 'setFilterMode'
  | 'setShowFilter'
  | 'handleFilterPanelKeyDown'
>;

const KdsFilterPanel = (props: KdsFilterPanelProps) => {
  const { l10n } = useLocalization();
  return (
    <>
      {props.showFilter && (
        <div
          ref={props.filterPanelRef}
          className="kds-filter-panel"
          role="listbox"
          tabIndex={-1}
          aria-multiselectable={props.activeTab !== 'completed'}
          aria-label={requiredLocalized(l10n, 'kds-filter-aria')}
          onKeyDown={props.handleFilterPanelKeyDown}
        >
          {props.activeTab === 'completed' ? (
            <CompletedFilterModes
              completedFilter={props.completedFilter}
              setCompletedFilter={props.setCompletedFilter}
              setShowFilter={props.setShowFilter}
            />
          ) : (
            <OpenFilterModes
              filterMode={props.filterMode}
              filterCats={props.filterCats}
              zones={props.zones}
              setFilterMode={props.setFilterMode}
              setFilterCats={props.setFilterCats}
              setShowFilter={props.setShowFilter}
            />
          )}
        </div>
      )}
    </>
  );
};

export function KdsHeaderLeft(props: KdsHeaderLeftProps) {
  const { l10n } = useLocalization();

  return (
        <div className="kds-header-left">
          <button
            type="button"
            className="kds-btn kds-btn--icon kds-back-btn"
            onClick={props.goToWorkspacePicker}
            aria-label={props.backAriaLabel ?? requiredLocalized(l10n, 'kds-back-aria')}
            data-testid="kds-topbar-back"
          >
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"><path d="M15 19l-7-7 7-7" /></svg>
          </button>
          {/* Filter dropdown — tab-aware (Open: All/Prepared/Cats, Completed: All/Dine in/Takeaway) */}
          <div className="kds-filter">
            <KdsFilterButton
              activeTab={props.activeTab}
              completedFilter={props.completedFilter}
              filterCats={props.filterCats}
              filterMode={props.filterMode}
              boardFiltered={props.boardFiltered}
              filterBtnRef={props.filterBtnRef}
              showFilter={props.showFilter}
              setShowFilter={props.setShowFilter}
              handleFilterBtnKeyDown={props.handleFilterBtnKeyDown}
            />
            <KdsFilterPanel
              activeTab={props.activeTab}
              completedFilter={props.completedFilter}
              filterCats={props.filterCats}
              filterMode={props.filterMode}
              zones={props.zones}
              filterPanelRef={props.filterPanelRef}
              showFilter={props.showFilter}
              setCompletedFilter={props.setCompletedFilter}
              setFilterCats={props.setFilterCats}
              setFilterMode={props.setFilterMode}
              setShowFilter={props.setShowFilter}
              handleFilterPanelKeyDown={props.handleFilterPanelKeyDown}
            />
          </div>
        </div>

  );
}
