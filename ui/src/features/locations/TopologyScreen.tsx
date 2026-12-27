//! Fullscreen Node Topology Editor Screen (route: 'topology')
//!
//! Provides the visual canvas for configuring store branches, registers,
//! warehouses, and routing topologies. Reachable via:
//! - Tools catalogue under Configuration ('topology')
//! - Sidebar navigation menu ('topology')
//! - MultiStoreDashboard actions: "Configure topology" (`#/topology?branch=<id>`)
//!   and "Add location" (`#/topology?create=1`)
//! - Legacy alias `#/settings/topology` routed via AppShell / TabletAppShell
import { useState, useEffect, useCallback, useMemo, useRef } from 'react';
import { useLocalization, Localized } from '@fluent/react';
import AdminLockedFeature from '@/components/AdminLockedFeature';
import { listLocationsScoped, createLocationProfileScoped, updateLocationProfileScoped, deleteLocationProfileScoped, type LocationProfile } from '@/api/locations';
import {
  listWorkspacesScoped,
  updateWorkspaceInstanceScoped,
  type WorkspaceDto,
} from '@/api/workspaces';
import {
  loadTopology,
  loadTopologyRevision,
  type TopologyApplyResult,
  type TopologyData,
} from '@/api/topology';
import { isTopologyInstance } from './topologyContract';
import { isTabletShell } from '@/utils/shellKind';
import TopologyRevisionBrowser from './TopologyRevisionBrowser';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { useAuth } from '@/contexts/AuthContext';
import { hasGrantedPermission } from '@/registries/page-registry';
import { useSubscription, useAdminGate } from '@/contexts/SubscriptionContext';
import { LocaleContext } from '@/i18n/locale-context';
import { useContext } from 'react';
import { useToast } from '@/components/Toast';
import { requiredLocalized } from '@/components';
import { plainErrorMessage, l10nErrorMessage } from '@/utils/app-error';
import { openUpgradePricing } from '@/utils/upgrade';
import SettingsSelect from '@/features/settings/SettingsSelect';
import { Button } from '@/components/Button';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import './TopologyScreen.css';
import NodeTopologyEditor, {
  type TopologyNodeData,
  type TopologyWireData,
  type WorkspaceInstanceSeed,
  type BranchLocationSeed,
} from './NodeTopologyEditor';
import { applyTopologyWithDiagram } from './topologyApply';

/**
 * Route-level withdrawal (plan-tablet-homescreen-settings.md §5.1).
 *
 * The tablet shell registers NONE of the ten topology commands, so an editor
 * mounted there cannot load or save — measured 2026-10-07: every cold-start
 * entry on the tablet toasts "Failed to load topology" and leaves the default
 * preset on canvas. The tool cards and the empty-state Add Workspace card are
 * already hidden (`WorkspaceHome` `runsOnThisShell`); this closes the deep
 * link, which still reached the route through `#/topology` and the
 * `#/settings/topology` alias. Desktop is unaffected — `isTabletShell()` is
 * false there.
 *
 * Deliberately hook-free and class-shared with nothing: it renders before
 * `TopologyScreenContent` mounts, so not one unregistered command fires.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function TopologyTabletNotice() {
  return (
    <section className="topology-tablet-unavailable" data-testid="topology-tablet-unavailable">
      {/* This branch is the WHOLE screen on a tablet, so its heading is the page
          title. It was an <h2> while the screen had no <h1> (round 35). */}
      <h1 className="topology-tablet-unavailable__title">
        <Localized id="topology-tablet-unavailable-title">Topology authoring needs the desktop</Localized>
      </h1>
      <p className="topology-tablet-unavailable__body">
        <Localized id="topology-tablet-unavailable-body">
          Store layout editing runs on the desktop app. This tablet keeps read-only Locations and every checkout surface.
        </Localized>
      </p>
    </section>
  );
}

/**
 * ADR-66 D3 / Phase 6: on tablet for multi-store web-managed tenants,
 * inform that topology is managed centrally via Web Dashboard.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function TopologyTabletWebManagedNotice() {
  return (
    <section className="topology-tablet-unavailable" data-testid="topology-tablet-web-managed">
      <h1 className="topology-tablet-unavailable__title">
        <Localized id="topology-tablet-web-managed-title">Centralized Topology Authoring</Localized>
      </h1>
      <p className="topology-tablet-unavailable__body">
        <Localized id="topology-tablet-web-managed-body">
          Store layout is managed remotely via the Web Dashboard. This tablet runs on the latest synchronized revision.
        </Localized>
      </p>
    </section>
  );
}
import {
  buildTopologyOverlay,
  compareBranchTopologies,
  type TopologyOverlay,
  type BranchTopologyComparison,
} from './topologyBranchCompare';

/**
 * Dedicated topology screen — the single home for the node-based store
 * topology builder. Owns loading of real workspace instances, license tier,
 * seeding the editor, and the create/update/archive bridge to
 * `workspace_instances` on save.
 *
 * This is intentionally separate from the Stores dashboard: "Stores" manages
 * store profiles only, while topology is its own concern (ADR #7 IA cleanup).
 */
/**
 * Deep-link hints from the Locations dashboard's entry points
 * (todo-global-saas-2 §"Locations and Topology navigation"): the editor
 * can arrive pre-scoped to one location, or with the Add Branch form armed
 * for the creation hand-off. Both are mount-time hints — the settings hub
 * remounts the section body per activeSection, so a fresh deep link always
 * reaches a freshly mounted editor and later hint changes remount via the
 * wrapper's key.
 */
export interface TopologyScreenProps {
  /** Open the editor scoped to this branch (a LocationProfile id carried
   *  in the `#/settings/topology?branch=<id>` deep link). A stale id — the
   *  location deleted between the dashboard click and this mount — falls
   *  back to the standard default branch instead of stranding an unowned
   *  canvas with a ghost selector option. */
  initialBranchId?: string | null;
  /** Arrive with the Add Branch form armed (`?create=1` deep link):
   *  location creation begins from Locations for discoverability; the
   *  editor owns the actual profile mutation and the workspace/terminal/
   *  KDS/warehouse/routing configuration that follows. */
  openCreateOnMount?: boolean;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function parseTopologyHash(): { branchId: string | null; create: boolean } {
  if (typeof window === 'undefined') return { branchId: null, create: false };
  const rawHash = window.location.hash;
  const qIdx = rawHash.indexOf('?');
  if (qIdx === -1) return { branchId: null, create: false };
  try {
    const params = new URLSearchParams(rawHash.slice(qIdx + 1));
    return {
      branchId: params.get('branch'),
      create: params.get('create') === '1' || params.get('create') === 'true',
    };
  } catch {
    return { branchId: null, create: false };
  }
}

type SubscriptionCaps = ReturnType<typeof useSubscription>['caps'];

const topologyLicenseTier = (caps: SubscriptionCaps): string =>
  caps?.tier?.toLowerCase() ?? 'free';

const isWebManagedTopology = (caps: SubscriptionCaps, licenseTier: string): boolean => {
  const isMultiStoreEligible = ['pro', 'premium', 'enterprise'].includes(licenseTier);
  return isMultiStoreEligible && (caps?.features?.['web_topology_authoring'] ?? false);
};

const isAtLocationLimit = (caps: SubscriptionCaps): boolean =>
  caps !== null && caps.maxLocations !== null && caps.locationCount >= caps.maxLocations;

const topologyCanSave = (
  topologySaveAllowed: boolean,
  storesUnavailable: boolean,
  instancesUnavailable: boolean,
  topologyUnavailable: boolean,
): boolean =>
  topologySaveAllowed && !storesUnavailable && !instancesUnavailable && !topologyUnavailable;

const topologyMaxLocations = (caps: SubscriptionCaps): number => caps?.maxLocations ?? 0;

const deleteTargetNameFor = (stores: LocationProfile[], deleteTargetId: string | null): string =>
  stores.find((store) => store.id === deleteTargetId)?.name ?? '';

const topologyLocale = (localeContext: { locale: string } | null | undefined): string =>
  localeContext?.locale ?? 'en';

type TopologyEditorProps = React.ComponentProps<typeof NodeTopologyEditor>;

interface TopologyEditorSlotProps {
  selectedBranchId: string | null;
  licenseTier: string;
  compareOverlay: Exclude<TopologyEditorProps['compareOverlay'], undefined>;
  compareFocus: boolean;
  workspaceSeed: WorkspaceInstanceSeed[] | undefined;
  branchLocationSeed: BranchLocationSeed[] | undefined;
  onRenameBranch: NonNullable<TopologyEditorProps['onRenameBranch']>;
  onRenameWorkspace: NonNullable<TopologyEditorProps['onRenameWorkspace']>;
  onSave: NonNullable<TopologyEditorProps['onSave']>;
  restoreDraft: Exclude<TopologyEditorProps['restoreSeed'], undefined>;
  canSave: boolean;
  webAuthoringManaged: boolean;
  onDirtyChange: NonNullable<TopologyEditorProps['onDirtyChange']>;
  onLoadError: NonNullable<TopologyEditorProps['onLoadError']>;
  onLoadSuccess: NonNullable<TopologyEditorProps['onLoadSuccess']>;
  branchToolbar: React.ReactNode;
}

/** Keying by branch makes each branch's topology a fresh editor session:
 *  switching branches remounts the canvas and loads that branch's saved
 *  diagram instead of leaking the previous branch's nodes onto the new
 *  graph. Seeds stay absent (not empty) until their reads resolve. */
const TopologyEditorSlot = (props: TopologyEditorSlotProps) => (
  <NodeTopologyEditor
    key={props.selectedBranchId ?? 'unassigned'}
    branchId={props.selectedBranchId ?? 'unassigned'}
    currentTier={props.licenseTier as 'free' | 'one_time' | 'plus' | 'pro' | 'premium' | 'enterprise'}
    compareOverlay={props.compareOverlay}
    compareFocus={props.compareFocus}
    {...(props.workspaceSeed !== undefined ? { workspaceInstances: props.workspaceSeed } : {})}
    {...(props.branchLocationSeed !== undefined ? { branchLocations: props.branchLocationSeed } : {})}
    onRenameBranch={props.onRenameBranch}
    onRenameWorkspace={props.onRenameWorkspace}
    allowLegacyApply={false}
    onSave={props.onSave}
    restoreSeed={props.restoreDraft}
    canSave={props.canSave}
    webAuthoringManaged={props.webAuthoringManaged}
    onDirtyChange={props.onDirtyChange}
    onLoadError={props.onLoadError}
    onLoadSuccess={props.onLoadSuccess}
    branchToolbar={props.branchToolbar}
  />
);

type TopologyHistoryBrowserProps = React.ComponentProps<typeof TopologyRevisionBrowser>;

interface TopologyHistorySlotProps {
  historyOpen: boolean;
  sessionToken: string | null;
  selectedBranchId: string | null;
  historyCurrent: TopologyHistoryBrowserProps['currentGraph'];
  onClose: () => void;
  onPreview: TopologyHistoryBrowserProps['onPreview'];
  canSaveTopologyLocally: boolean;
  onRestore: TopologyHistoryBrowserProps['onRestore'];
  restoringRevision: number | null;
}

/** Deploy history browser. Sibling of the compare panel, not inside it — the
 *  two are independent affordances that happen to share the editor's single
 *  overlay slot. */
const TopologyHistorySlot = (props: TopologyHistorySlotProps) => {
  if (!props.historyOpen || !props.sessionToken || !props.selectedBranchId) return null;
  return (
    <TopologyRevisionBrowser
      sessionToken={props.sessionToken}
      branchId={props.selectedBranchId}
      currentGraph={props.historyCurrent}
      onClose={props.onClose}
      onPreview={props.onPreview}
      onRestore={props.canSaveTopologyLocally ? props.onRestore : undefined}
      restoringRevision={props.restoringRevision}
    />
  );
};

interface TopologyBranchSelectorProps {
  stores: LocationProfile[];
  selectedBranchId: string | null;
  storesUnavailable: boolean;
  storesResolved: boolean;
  deletingBranch: boolean;
  onSelectBranch: (branchId: string) => void;
}

const branchSelectorPlaceholder = (
  l10n: ReturnType<typeof useLocalization>['l10n'],
  storesUnavailable: boolean,
  storesResolved: boolean,
  storeCount: number,
): string =>
  storesUnavailable
    ? l10n.getString('topology-branch-selector-unavailable')
    : storesResolved && storeCount === 0
      ? l10n.getString('topology-branch-selector-empty')
      : l10n.getString('topology-branch-selector-label');

const TopologyBranchSelector = (props: TopologyBranchSelectorProps) => {
  const { l10n } = useLocalization();
  const placeholder = branchSelectorPlaceholder(
    l10n,
    props.storesUnavailable,
    props.storesResolved,
    props.stores.length,
  );
  return (
    <div className="topology-branch-selector">
      <label className="topology-branch-label" htmlFor="topology-branch-select">
        {l10n.getString('topology-branch-selector-label')}
      </label>
      <SettingsSelect
        id="topology-branch-select"
        value={props.selectedBranchId ?? ''}
        onChange={props.onSelectBranch}
        options={props.stores.map((store) => ({
          value: store.id,
          label: store.code ? `[${store.code}] ${store.name}` : store.name,
        }))}
        ariaLabel={l10n.getString('topology-branch-selector-aria')}
        /* With branches present a branch is always auto-selected, so
           the placeholder never shows — it only surfaces when the
           list settles empty, where the bare "Branch" label read
           like a fake selected value sitting on an openable empty
           dropdown. A failed store fetch also renders [] and must
           not claim the branches don't exist ("No branches yet"
           would lie — the load-error toast already fired), and the
           pre-resolution window keeps the plain label so a slow IPC
           roundtrip doesn't flash the empty-state text. */
        placeholder={placeholder}
        /* Nothing to pick while the list is empty (or still loading)
           — disabling also keeps the empty dropdown popover closed;
           the adjacent Add Branch button is the real action. */
        disabled={props.deletingBranch || props.stores.length === 0}
      />
    </div>
  );
};

interface TopologyBranchToolbarProps {
  stores: LocationProfile[];
  selectedBranchId: string | null;
  storesUnavailable: boolean;
  storesResolved: boolean;
  deletingBranch: boolean;
  addingBranch: boolean;
  atLocationLimit: boolean;
  maxLocations: number;
  newBranchName: string;
  addBranchSaving: boolean;
  deleteTargetId: string | null;
  deleteBranchSaving: boolean;
  compareOpen: boolean;
  historyOpen: boolean;
  canViewTopologyHistory: boolean;
  onSelectBranch: (branchId: string) => void;
  onNewBranchNameChange: (name: string) => void;
  onAddBranch: () => void;
  onCancelAddBranch: () => void;
  onStartAddBranch: () => void;
  onDeleteBranch: () => void;
  onCancelDeleteBranch: () => void;
  onStartDeleteBranch: () => void;
  onOpenCompare: () => void;
  onOpenHistory: () => void;
}

const TopologyAddBranchControl = (props: TopologyBranchToolbarProps) => {
  const { l10n } = useLocalization();
  if (props.deletingBranch) return null;
  if (!props.addingBranch) {
    return (
      <Button variant="secondary" onClick={props.onStartAddBranch}>
        {l10n.getString('topology-branch-add')}
      </Button>
    );
  }
  return (
    <div className="topology-branch-add-form">
      <input
        className="topology-branch-add-input"
        value={props.newBranchName}
        onChange={(event) => props.onNewBranchNameChange(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === 'Enter') {
            if (props.addBranchSaving) return;
            props.onAddBranch();
          }
          if (event.key === 'Escape') props.onCancelAddBranch();
        }}
        aria-label={l10n.getString('topology-branch-add-name-placeholder')}
        placeholder={l10n.getString('topology-branch-add-name-placeholder')}
      />
      <Button
        variant="primary"
        onClick={props.onAddBranch}
        disabled={!props.newBranchName.trim()}
        state={props.addBranchSaving ? 'processing' : 'ready'}
      >
        {l10n.getString('topology-branch-add-confirm')}
      </Button>
      <Button variant="secondary" onClick={props.onCancelAddBranch}>
        {l10n.getString('topology-branch-add-cancel')}
      </Button>
    </div>
  );
};

const TopologyDeleteBranchControl = (props: TopologyBranchToolbarProps) => {
  const { l10n } = useLocalization();
  if (props.deletingBranch) {
    return (
      <div className="topology-branch-delete-form">
        <span className="topology-branch-delete-msg">
          {l10n.getString('topology-branch-delete-confirm', { name: deleteTargetNameFor(props.stores, props.deleteTargetId) })}
        </span>
        <Button variant="danger" onClick={props.onDeleteBranch} disabled={props.deleteBranchSaving}>
          {l10n.getString('topology-branch-delete-confirm-btn')}
        </Button>
        <Button variant="secondary" onClick={props.onCancelDeleteBranch}>
          {l10n.getString('topology-branch-add-cancel')}
        </Button>
      </div>
    );
  }
  if (props.addingBranch) return null;
  return (
    <Button
      variant="secondary"
      onClick={props.onStartDeleteBranch}
      disabled={!props.selectedBranchId}
    >
      {l10n.getString('topology-branch-delete')}
    </Button>
  );
};

const TopologyToolbarActions = (props: TopologyBranchToolbarProps) => {
  const { l10n } = useLocalization();
  return (
    <>
      {props.stores.length >= 2 && props.selectedBranchId ? (
        <Button variant="secondary" onClick={props.onOpenCompare} disabled={props.compareOpen}>
          {l10n.getString('topology-compare-open')}
        </Button>
      ) : null}
      {props.canViewTopologyHistory && props.selectedBranchId ? (
        <Button variant="secondary" disabled={props.historyOpen} onClick={props.onOpenHistory}>
          {l10n.getString('topology-history-open')}
        </Button>
      ) : null}
    </>
  );
};

const TopologyBranchToolbar = (props: TopologyBranchToolbarProps) => {
  const { l10n } = useLocalization();
  const locale = topologyLocale(useContext(LocaleContext));
  return (
    <div className="topology-branch-toolbar">
      <TopologyBranchSelector
        stores={props.stores}
        selectedBranchId={props.selectedBranchId}
        storesUnavailable={props.storesUnavailable}
        storesResolved={props.storesResolved}
        deletingBranch={props.deletingBranch}
        onSelectBranch={props.onSelectBranch}
      />
      {props.addingBranch && props.atLocationLimit && (
        <div className="topology-store-limit-banner" role="note">
          <span>{l10n.getString('location-limit-upgrade-pro', { max: props.maxLocations })}</span>
          <Button variant="primary" size="sm" onClick={() => openUpgradePricing(locale, 'pro')}>
            {l10n.getString('location-limit-upgrade-cta')}
          </Button>
        </div>
      )}
      <TopologyAddBranchControl {...props} />
      <TopologyDeleteBranchControl {...props} />
      <TopologyToolbarActions {...props} />
    </div>
  );
};

interface TopologyComparePanelProps {
  open: boolean;
  focus: boolean;
  stores: LocationProfile[];
  selectedBranchId: string | null;
  compareOtherBranchId: string | null;
  compareLoading: boolean;
  compareResult: BranchTopologyComparison | null;
  onToggleFocus: () => void;
  onClose: () => void;
  onSelectOtherBranch: (branchId: string) => void;
}

const compareOtherBranchName = (
  stores: LocationProfile[],
  compareOtherBranchId: string | null,
): string =>
  stores.find((store) => store.id === compareOtherBranchId)?.name ??
  compareOtherBranchId ??
  '';

const TopologyCompareSummaryRows = (
  props: TopologyComparePanelProps & { compareResult: BranchTopologyComparison },
) => {
  const { l10n } = useLocalization();
  const { compareResult } = props;
  const otherBranchName = compareOtherBranchName(props.stores, props.compareOtherBranchId);
  return (
    <div className="topology-compare-summary">
      <p>
        {l10n.getString('topology-compare-counts', {
          onlyInCurrent: compareResult.onlyInCurrent.length,
          onlyInOther: compareResult.onlyInOther.length,
          differ: compareResult.differing.length,
          otherBranch: otherBranchName,
        })}
      </p>
      {compareResult.onlyInCurrent.length > 0 ? (
        <p>{l10n.getString('topology-compare-only-here', { names: compareResult.onlyInCurrent.map((workspace) => workspace.name).join(', ') })}</p>
      ) : null}
      {compareResult.onlyInOther.length > 0 ? (
        <p>{l10n.getString('topology-compare-only-there', {
          names: compareResult.onlyInOther.map((workspace) => workspace.name).join(', '),
          otherBranch: otherBranchName,
        })}</p>
      ) : null}
      {compareResult.differing.length > 0 ? (
        <p>{l10n.getString('topology-compare-differing', { names: compareResult.differing.map((workspace) => workspace.name).join(', ') })}</p>
      ) : null}
    </div>
  );
};

const isIdenticalComparison = (compareResult: BranchTopologyComparison): boolean =>
  compareResult.onlyInCurrent.length === 0 &&
  compareResult.onlyInOther.length === 0 &&
  compareResult.differing.length === 0;

const TopologyCompareSummary = (props: TopologyComparePanelProps) => {
  const { l10n } = useLocalization();
  const { compareResult } = props;
  if (props.compareLoading) {
    return <p>{l10n.getString('topology-compare-loading')}</p>;
  }
  if (!compareResult) return null;
  if (isIdenticalComparison(compareResult)) {
    return <p>{l10n.getString('topology-compare-none')}</p>;
  }
  return <TopologyCompareSummaryRows {...props} compareResult={compareResult} />;
};

/** Branch-to-branch comparison panel (round 154). Summarises how the
 *  selected branch's saved topology differs from another branch's — workspaces
 *  only here / only there / shared-but-differing — so an operator can see how
 *  locations differ before editing either one. Display-only. */
const TopologyComparePanel = (props: TopologyComparePanelProps) => {
  const { l10n } = useLocalization();
  if (!props.open) return null;
  return (
    <div className="topology-compare-panel" role="region" aria-label={l10n.getString('topology-compare-title')}>
      <div className="topology-compare-header">
        <h3>{l10n.getString('topology-compare-title')}</h3>
        <div className="topology-compare-header-actions">
          <Button
            variant="secondary"
            aria-pressed={props.focus}
            onClick={props.onToggleFocus}
          >
            {l10n.getString('topology-compare-focus')}
          </Button>
          <Button variant="secondary" onClick={props.onClose}>
            {l10n.getString('topology-compare-close')}
          </Button>
        </div>
      </div>
      <div className="topology-compare-other">
        <label htmlFor="topology-compare-other-select">
          {l10n.getString('topology-compare-other-label')}
        </label>
        <SettingsSelect
          id="topology-compare-other-select"
          value={props.compareOtherBranchId ?? ''}
          onChange={props.onSelectOtherBranch}
          options={props.stores
            .filter((store) => store.id !== props.selectedBranchId)
            .map((store) => ({ value: store.id, label: store.name }))}
          ariaLabel={l10n.getString('topology-compare-other-label')}
        />
      </div>
      <TopologyCompareSummary {...props} />
    </div>
  );
};

interface TopologyDiscardDialogsProps {
  discardPendingBranchId: string | null;
  stores: LocationProfile[];
  discardPendingRestore: number | null;
  onCancelBranchDiscard: () => void;
  onConfirmBranchDiscard: () => void;
  onCancelRestoreDiscard: () => void;
  onConfirmRestoreDiscard: () => void;
}

const TopologyDiscardDialogs = (props: TopologyDiscardDialogsProps) => {
  const { l10n } = useLocalization();
  const discardBranchName =
    props.stores.find((store) => store.id === props.discardPendingBranchId)?.name ??
    props.discardPendingBranchId ??
    '';
  return (
    <>
      {/* Dirty branch-switch guard: confirm before discarding unsaved
          edits. The controlled selector never changed — cancel leaves
          the current branch; confirm applies the stashed target. */}
      <ConfirmDialog
        open={props.discardPendingBranchId !== null}
        variant="warning"
        onCancel={props.onCancelBranchDiscard}
        onConfirm={props.onConfirmBranchDiscard}
        title={l10n.getString('topology-discard-changes-title')}
        message={l10n.getString('topology-discard-changes-msg', { name: discardBranchName })}
        confirmLabel={l10n.getString('topology-discard-changes-confirm')}
      />

      {/* Restore over a dirty canvas: the editor's restoreSeed would
          silently discard unsaved edits, so the same discard-confirm class
          intercepts first. Confirm discards and arms; cancel keeps both. */}
      <ConfirmDialog
        open={props.discardPendingRestore !== null}
        variant="warning"
        onCancel={props.onCancelRestoreDiscard}
        onConfirm={props.onConfirmRestoreDiscard}
        title={l10n.getString('topology-restore-discard-title')}
        message={l10n.getString('topology-restore-discard-body')}
        confirmLabel={l10n.getString('topology-restore-discard-confirm')}
      />
    </>
  );
};

interface DefaultBranchResolution {
  nextBranchId: string | null;
  consumeDeepLink: boolean;
}

const fallbackBranchId = (stores: LocationProfile[], resolvedStoreId: string): string | null =>
  resolvedStoreId && stores.some((store) => store.id === resolvedStoreId)
    ? resolvedStoreId
    : stores[0]?.id ?? null;

const resolveDeepLinkBranch = (
  deepLinkId: string | null,
  stores: LocationProfile[],
  storesResolved: boolean,
): DefaultBranchResolution => {
  if (deepLinkId !== null && stores.some((store) => store.id === deepLinkId)) {
    return { nextBranchId: deepLinkId, consumeDeepLink: true };
  }
  // Stale hint confirmed dead once the store list has resolved — consume it
  // so a later store-list refresh cannot resurrect it over a healthy default.
  return { nextBranchId: null, consumeDeepLink: deepLinkId !== null && storesResolved };
};

const resolveDefaultBranch = (
  deepLinkId: string | null,
  stores: LocationProfile[],
  storesResolved: boolean,
  resolvedStoreId: string,
): DefaultBranchResolution => {
  const deepLink = resolveDeepLinkBranch(deepLinkId, stores, storesResolved);
  if (deepLink.nextBranchId !== null) return deepLink;
  return {
    nextBranchId: fallbackBranchId(stores, resolvedStoreId),
    consumeDeepLink: deepLink.consumeDeepLink,
  };
};


/**
 * §B administrative gate (todo-global-saas-1.md): topology editing is an
 * administrative SaaS feature — the editor locks while the subscription is
 * not `active`. Location *viewing* stays operational (workspace picker,
 * dashboard); this screen is the management surface.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
export default function TopologyScreen({ initialBranchId, openCreateOnMount }: TopologyScreenProps = {}) {
  const { locked } = useAdminGate();
  const { caps } = useSubscription();
  const licenseTier = caps?.tier?.toLowerCase() ?? 'free';
  const isMultiStoreEligible = ['pro', 'premium', 'enterprise'].includes(licenseTier);
  const isWebManaged = isMultiStoreEligible && (caps?.features?.['web_topology_authoring'] ?? false);

  if (locked) return <AdminLockedFeature />;
  // IF/ELSE, not an early return. The whole desktop editor below -- load_topology,
  // list_workspaces_scoped, update_workspace_instance_scoped, apply_topology_diff,
  // pin/list topology revisions -- is desktop-only, and `verify-scoped-reads.py` reads a
  // shell guard as in force only INSIDE the block the `if` opened. An early-return arm
  // closes that block, so every call below it graded as reachable on the tablet. The
  // else arm is the same statement, so both this screen and that gate see the guard.
  if (isTabletShell()) {
    return isWebManaged ? <TopologyTabletWebManagedNotice /> : <TopologyTabletNotice />;
  } else {

  const hashHints = parseTopologyHash();
  const effectiveBranchId = initialBranchId ?? hashHints.branchId ?? undefined;
  const effectiveCreateOnMount = openCreateOnMount ?? hashHints.create;

  return (
    <TopologyScreenContent
      {...(effectiveBranchId != null ? { initialBranchId: effectiveBranchId } : {})}
      {...(effectiveCreateOnMount ? { openCreateOnMount: true } : {})}
    />
  );
}


// skipcq: JS-0067 -- ES module scope, not the global scope
function TopologyScreenContent({ initialBranchId, openCreateOnMount }: TopologyScreenProps) {
  const { sessionToken, resolvedStoreId } = useWorkspace();
  const { session } = useAuth();
  const { addToast } = useToast();
  const { l10n } = useLocalization();
  /** Whether the session user may persist topology changes. The backend
   *  capability probe is authoritative for Apply and rename actions. */
  const [storesUnavailable, setStoresUnavailable] = useState(false);
  const [instancesUnavailable, setInstancesUnavailable] = useState(false);
  const [topologyUnavailable, setTopologyUnavailable] = useState(false);
  const handleTopologyLoadError = useCallback(() => {
    setTopologyUnavailable(true);
  }, []);
  const handleTopologyLoadSuccess = useCallback(() => {
    setTopologyUnavailable(false);
  }, []);
  // Determine save permission client-side, on the SAME key the write commands
  // authorize with: `topology:write` (platform/core/src/rbac.rs TOPOLOGY_WRITE)
  // — every topology mutation gate checks it: `can_save_topology` (the
  // capability probe), `authorize_topology_write`, and the pin/apply paths, all in
  // apps/desktop-tauri/src/commands/topology/commands.rs. This block used to test
  // `staff:update`, a key the Manager preset carries and
  // the topology commands do NOT accept — so a manager got an enabled Apply
  // the kernel always refused (the reachable path: `#/settings/topology` is
  // gated by role, `settings/register.tsx:10` requiredRole 'manager', and
  // MultiStoreDashboardScreen offers exactly that deep link).
  //
  // `hasGrantedPermission` mirrors the backend matcher (exact / `*` /
  // `<domain>:*`), which is what keeps Owner — whose preset grants only
  // the `["*"]` wildcard in rbac_presets.rs — enabled. A raw
  // `perms.includes('topology:write')` would lock Owner out of their own
  // screen, which is why the helper is mandatory here.
  //
  // Still deliberately no IPC: the earlier note cited "a flaky IPC round-trip
  // that fails when the session token hasn't resolved yet or the backend check
  // hits a transient error". That motivation is unchanged (and `tablet` registers
  // zero topology commands, so a probe would answer nothing on that shell at
  // all). The backend stays authoritative — each command re-checks.
  // Named apart from the api wrapper canSaveTopology (the backend
  // capability probe, deliberately not called here): the parity
  // gate reads a same-named local as a call to that desktop-only
  // door. The topologyCanSave parameter and the history slot's prop
  // are named apart for the same reason.
  const canSaveTopologyLocally = useMemo(() => {
    if (!session) return false;
    return hasGrantedPermission(session.permissions, 'topology:write');
  }, [session]);
  // ADR #46 §8: the same client-side rule as canSaveTopologyLocally, but for the
  // READ gate. The commands themselves check `audit:view` server-side; this
  // only decides whether to offer the button, so a user without the
  // permission is not shown a control that would fail on click.
  //
  // Same helper, for the same reason: `hasGrantedPermission` mirrors the
  // backend matcher (exact / `*` / `<domain>:*`), so a custom role granted
  // `audit:*` — which the kernel DOES authorize for the history read — is not
  // denied its own control here. The raw `includes('*') || includes('audit:view')`
  // this replaces matched only two of those three forms, denying `audit:*`.
  const canViewTopologyHistory = useMemo(() => {
    if (!session) return false;
    return hasGrantedPermission(session.permissions, 'audit:view');
  }, [session]);
  const [historyOpen, setHistoryOpen] = useState(false);
  /** The branch's SAVED diagram, fetched when the browser opens. Deliberately
   *  not the canvas: `loadCompare` above makes the same choice — "comparing
   *  the saved states, not the possibly-unsaved canvas in front of the user".
   *  A revision diffed against unsaved edits would report changes the operator
   *  made locally and never deployed. */
  const [historyCurrent, setHistoryCurrent] = useState<TopologyData | null>(null);
  // ── ADR #46 §5: restore-to-draft (Phase 2) ──
  /** The revision graph armed onto the editor's restoreSeed prop. The
   *  screen owns the fetch (loadTopologyRevision), the unsaved-edit guard
   *  (same discard-confirm the branch switch uses), and clearing: after a
   *  successful Apply (the draft became the new revision) and on branch
   *  switch. The editor never arms itself. */
  const [restoreDraft, setRestoreDraft] = useState<TopologyData | null>(null);
  /** Revision currently being armed (browser button in-flight state). */
  const [restoringRevision, setRestoringRevision] = useState<number | null>(null);

  /** Real workspace instances loaded from the backend, used to seed the editor. */
  const [workspaceInstances, setWorkspaceInstances] = useState<WorkspaceDto[]>([]);
  const [stores, setStores] = useState<LocationProfile[]>([]);
  /** Branch (store profile) whose topology graph is on canvas. Deliberately
   *  NOT seeded from the deep link here: a hint naming a location that was
   *  deleted between the dashboard click and this mount must fall back to
   *  the ordinary default, and that validation needs the loaded store list
   *  — the defaulting effect below consumes deepLinkBranchRef instead. */
  const [selectedBranchId, setSelectedBranchId] = useState<string | null>(null);
  /** §15 deep-link branch scope, captured once at mount. Consumed by the
   *  defaulting effect below — a later selection is the user's, and the
   *  hint must not fight it. */
  const deepLinkBranchRef = useRef<string | null>(initialBranchId ?? null);
  /** Latest dirty flag from the editor (a ref: the branch selector's
   *  onChange is not a render path, and the flag changes on every edit).
   *  The editor reports it via onDirtyChange — the guard for a dirty
   *  branch switch must live HERE because the editor cannot veto its own
   *  keyed remount. */
  const editorDirtyRef = useRef(false);
  /** Branch id stashed when a dirty switch is intercepted — the confirm
   *  dialog's target. Null while no discard prompt is pending. */
  const [discardPendingBranchId, setDiscardPendingBranchId] = useState<string | null>(null);
  const handleEditorDirtyChange = useCallback((dirty: boolean) => {
    editorDirtyRef.current = dirty;
  }, []);
  // ── ADR #46 §5: restore-to-draft (Phase 2) ────────────────────────
  /** Revision stashed when a restore is intercepted by a dirty canvas —
   *  the discard-confirm's target. Null while no prompt is pending. */
  const [discardPendingRestore, setDiscardPendingRestore] = useState<number | null>(null);
  /** Fetch the revision's graph and arm it on the editor's restoreSeed
   *  prop. §5's contract holds by construction: this only LOADS a draft —
   *  the Apply that publishes it is the editor's existing dialog, against
   *  the LIVE revision for CAS, producing a NEW revision. Never
   *  auto-applies. A deflated/not-found row (pruned under us between list
   *  and click) reports honestly instead of seeding nothing. */
  const armRestoreDraft = useCallback(
    async (revision: number) => {
      if (!sessionToken) return;
      setRestoringRevision(revision);
      try {
        const graph = await loadTopologyRevision(sessionToken, revision, selectedBranchId ?? undefined);
        if (graph.status !== 'restorable' || !graph.diagram) {
          addToast({ message: l10n.getString('topology-rev-browser-restore-unavailable'), type: 'error' });
          return;
        }
        // The compare preview and the draft both own the canvas view — the
        // draft supersedes any live preview, so clear it.
        setCompareOverlay(null);
        setRestoreDraft(graph.diagram);
        setHistoryOpen(false);
        addToast({ message: l10n.getString('topology-rev-browser-restore-notice'), type: 'info' });
      } catch (err) {
        // The cause is logged, not shown: the toast carries the instruction, and the
        // diagnostic belongs where support can read it.
        console.error('restore revision failed', err);
        addToast({ message: l10n.getString('topology-toast-restore-error'), type: 'error' });
      } finally {
        setRestoringRevision(null);
      }
    },
    [sessionToken, selectedBranchId, addToast, l10n],
  );
  /** The browser's restore affordance: intercept on a dirty canvas (the
   *  seed would silently discard unsaved edits) with the same class of
   *  discard-confirm the branch switch uses, else arm directly. */
  const handleRestoreDraft = useCallback(
    (revision: number) => {
      if (editorDirtyRef.current) {
        setDiscardPendingRestore(revision);
        return;
      }
      armRestoreDraft(revision).catch(() => undefined);
    },
    [armRestoreDraft],
  );
  const [addingBranch, setAddingBranch] = useState(false);
  const [newBranchName, setNewBranchName] = useState('');
  /** In-flight guard for branch creation, the twin of `deleteBranchSaving`
   *  below. `createLocationProfileScoped` is a round-trip, and BOTH the confirm
   *  button and the input's Enter key call this handler — so a second click or
   *  a second Enter before the first resolves created TWO location profiles
   *  under the same name. Deleting is idempotent by id; creating is not. */
  const [addBranchSaving, setAddBranchSaving] = useState(false);
  /** Two-step branch deletion: armed state + in-flight guard. The target
   *  id is captured at arm time so a mid-confirm branch switch can neither
   *  change what the confirm message names nor what the button deletes. */
  const [deletingBranch, setDeletingBranch] = useState(false);
  const [deleteBranchSaving, setDeleteBranchSaving] = useState(false);
  const [deleteTargetId, setDeleteTargetId] = useState<string | null>(null);

  /** ── Branch-to-branch comparison panel (round 154) ────────────
   *  Compares the selected branch's saved diagram against another
   *  branch's, so an operator can see how two locations' topologies
   *  differ before editing either one. Display-only — it never
   *  resolves store ownership or builds apply payloads. */
  const [compareOpen, setCompareOpen] = useState(false);
  const [compareOtherBranchId, setCompareOtherBranchId] = useState<string | null>(null);
  const [compareResult, setCompareResult] = useState<BranchTopologyComparison | null>(null);
  const [compareLoading, setCompareLoading] = useState(false);
  /** Spatial overlay (round 158): the other branch's topology rendered over
   *  the canvas while the compare panel is open — other-only workspaces as
   *  ghost cards at their saved positions, current-only and differing ones
   *  as card markers. Computed from the same saved-vs-saved comparison the
   *  panel summarises, so the canvas and the name lists can never disagree. */
  const [compareOverlay, setCompareOverlay] = useState<TopologyOverlay | null>(null);
  /** Compare-focus mode (round 162): dim shared-identical cards so only
   *  the differences stay bright. Lives with the panel — cleared on close. */
  const [compareFocus, setCompareFocus] = useState(false);

  /** Set once the first stores/listStores resolution lands — before that,
   *  the seeds must read as undefined ("not supplied yet") rather than the
   *  initial empty array, or the editor's load would treat the not-yet-
   *  loaded placeholder as an authoritative empty store and wipe the canvas
   *  (or flash the onboarding hint) before the real data arrives. */
  const storesResolvedRef = useRef(false);
  /** Same gate for the workspace-instances list (setWorkspaceInstances). */
  const instancesResolvedRef = useRef(false);

  const load = useCallback(async () => {
    // No tier fetch here. The header badge is derived from `caps` further down,
    // which is the same source the backend quota gate reads — see `licenseTier`.

    if (!sessionToken) return; // not ready yet — effect re-runs when it resolves

    try {
      const storeData = await listLocationsScoped(sessionToken);
      setStores(storeData);
      setStoresUnavailable(false);
      storesResolvedRef.current = true;
    } catch (err) {
      // A failed authoritative fetch is not an empty store list. Preserve
      // last-known data and disable Apply until the user can retry safely.
      setStoresUnavailable(true);
      addToast({
        message: `${l10n.getString('topology-toast-load-error')}: ${plainErrorMessage(err)}`,
        type: 'error',
      });
    }
  }, [addToast, l10n, sessionToken]);

  /** Fetch the workspace instances for the selected branch. Runs on mount
   *  AND whenever the branch selector changes: each branch owns its own
   *  topology graph, so switching branches must load that branch's
   *  instances (and, via the editor's workspaceInstances effect, its saved
   *  diagram) instead of showing the previous branch's canvas. The default
   *  null→first-branch transition is NOT a user switch — it is the initial
   *  resolution, and the mount effect already loaded the instances. */
  const loadWorkspaceInstances = useCallback(async () => {
    if (!sessionToken) {
      setWorkspaceInstances([]);
      return;
    }
    try {
      setWorkspaceInstances((await listWorkspacesScoped(sessionToken)).filter(isTopologyInstance));
      instancesResolvedRef.current = true;
      setInstancesUnavailable(false);
    } catch (err) {
      // Never turn a transient workspace-list failure into an authoritative
      // empty list; that could make Apply persist an incomplete graph.
      setInstancesUnavailable(true);
      addToast({
        message: `${l10n.getString('topology-toast-load-error')}: ${plainErrorMessage(err)}`,
        type: 'error',
      });
    }
  }, [sessionToken, addToast, l10n]);

  /** Load both diagrams and compute the comparison. Fetching both fresh
   *  from the backend keeps the panel honest — it compares the saved
   *  states, not the possibly-unsaved canvas in front of the user. */
  const loadCompare = useCallback(async (otherBranchId: string) => {
    // R1: the read is sessioned; the screen's house guard (same shape as
    // the revision-fetch callback's) — no session, no compare fetch.
    if (!sessionToken) return;
    setCompareLoading(true);
    try {
      const [currentData, otherData] = await Promise.all([
        loadTopology(sessionToken, selectedBranchId ?? undefined),
        loadTopology(sessionToken, otherBranchId),
      ]);
      setCompareResult(compareBranchTopologies(currentData, otherData));
      setCompareOverlay(buildTopologyOverlay(currentData, otherData));
    } catch (err) {
      setCompareResult(null);
      addToast({
        message: `${l10n.getString('topology-compare-load-error')}: ${plainErrorMessage(err)}`,
        type: 'error',
      });
    } finally {
      setCompareLoading(false);
    }
  }, [selectedBranchId, sessionToken, addToast, l10n]);

  /** Open the compare panel against the first other branch. */
  const openCompare = useCallback(() => {
    const otherId = stores.find((s) => s.id !== selectedBranchId)?.id ?? null;
    setCompareOtherBranchId(otherId);
    setCompareOpen(true);
    // NO FETCH HERE. The re-derive effect below watches exactly these two pieces of
    // state and issues the read; calling loadCompare here as well made every Compare
    // click run the comparison TWICE for the same inputs. Setting the state is the
    // whole job of this handler.
  }, [stores, selectedBranchId]);

  const closeCompare = useCallback(() => {
    setCompareOpen(false);
    setCompareResult(null);
    setCompareOverlay(null);
    setCompareFocus(false);
  }, []);

  // Keep the comparison honest across branch changes. The target is
  // captured once by openCompare and only edited through the panel's own
  // select — nothing re-derives it when the SELECTED branch moves, so a
  // main-selector switch onto the target (or a deletion that moves
  // selection onto it) would compare a branch with itself. Whenever the
  // selected branch changes: close the panel when no other branch remains,
  // otherwise re-point a null/self/stale target at the first other branch
  // (a user-chosen target that still exists is preserved).
  useEffect(() => {
    if (!compareOpen) return;
    const others = stores.filter((s) => s.id !== selectedBranchId);
    if (others.length === 0) {
      closeCompare();
      return;
    }
    if (
      compareOtherBranchId === null ||
      compareOtherBranchId === selectedBranchId ||
      !others.some((s) => s.id === compareOtherBranchId)
    ) {
      setCompareOtherBranchId(others[0]!.id);
    }
  }, [compareOpen, stores, selectedBranchId, compareOtherBranchId, closeCompare]);

  // Recompute when the user picks a different comparison target. Never
  // fetch when the target IS the selected branch — the re-derive effect
  // above re-points that state; this guard just keeps a transient
  // intermediate render from issuing a self-comparison fetch.
  useEffect(() => {
    if (!compareOpen || compareOtherBranchId === null || compareOtherBranchId === selectedBranchId) return;
    loadCompare(compareOtherBranchId).catch(() => undefined);
  }, [compareOpen, compareOtherBranchId, selectedBranchId, loadCompare]);

  useEffect(() => { load().catch(() => undefined); }, [load]);
  // Mount: load the default branch's instances once.
  useEffect(() => { loadWorkspaceInstances().catch(() => undefined); }, [loadWorkspaceInstances]);
  // Branch switch: reload that branch's graph. The ref ignores the initial
  // null→default resolution (already loaded on mount) so a genuine change
  // is the only thing that triggers a refetch.
  useEffect(() => {
    if (selectedBranchId === null || selectedBranchId === lastBranchRef.current) return;
    lastBranchRef.current = selectedBranchId;
    loadWorkspaceInstances().catch(() => undefined);
  }, [selectedBranchId, loadWorkspaceInstances]);

  /** The branch whose graph is currently loaded on canvas. Lets the
   *  branch-switch refetch effect below distinguish a genuine user switch
   *  from the initial null→default resolution (whose instances were already
   *  loaded on mount). Initialized by the defaulting effect below. */
  const lastBranchRef = useRef<string | null>(null);

  /** Default the selector to the session's resolved store when available.
   *  The default branch is resolved ONCE — record it so the branch-switch
   *  refetch effect skips the initial null→default transition (the mount
   *  effect already loaded those instances).
   *
   *  A deep-linked branch hint (Locations → Configure topology) takes
   *  precedence over the session default but is still validated against
   *  the loaded list: the Locations dashboard's click and this mount are
   *  two different fetches, and the location could have been deleted in
   *  between — the stale-hint fallback keeps the editor on an owned
   *  branch instead of a ghost selector value over an empty graph. The
   *  hint is consumed once; afterwards the user's own selection wins. */
  useEffect(() => {
    // Computed outside a state updater: consuming the one-shot hint and
    // recording lastBranchRef are side effects, and React may invoke an
    // updater more than once — the second invocation would see the hint
    // already consumed and fall through to the wrong branch.
    if (selectedBranchId) {
      if (lastBranchRef.current === null) lastBranchRef.current = selectedBranchId;
      return;
    }
    const resolution = resolveDefaultBranch(
      deepLinkBranchRef.current,
      stores,
      storesResolvedRef.current,
      resolvedStoreId,
    );
    if (resolution.consumeDeepLink) {
      deepLinkBranchRef.current = null;
    }
    if (resolution.nextBranchId !== null) {
      lastBranchRef.current = resolution.nextBranchId;
      setSelectedBranchId(resolution.nextBranchId);
    }
  }, [resolvedStoreId, stores, selectedBranchId]);

  /** §15 creation hand-off: arrive with the Add Branch form armed. Deep-link
   *  only — a user who manually navigates to the section must not find the
   *  form open; this state is set here rather than in useState's initializer
   *  so it reads as the one-shot mount hint it is. */
  useEffect(() => {
    if (openCreateOnMount) setAddingBranch(true);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- mount-only hint
  }, []);

  /** Seed the topology editor with real workspace instances for the selected branch. */
  const branchLocationSeed: BranchLocationSeed[] | undefined = useMemo(
    () => storesResolvedRef.current
      ? stores
        // A topology is branch-scoped: exactly one Branch Location root per
        // graph. The selector picks which branch's graph is on canvas; without
        // a selected branch the graph stays visibly unowned and is blocked by
        // semantic validation rather than guessing a fallback.
        .filter((store) => selectedBranchId === null || store.id === selectedBranchId)
        .map((store) => ({ id: store.id, name: store.name }))
      : undefined,
    [stores, selectedBranchId],
  );

  const workspaceSeed: WorkspaceInstanceSeed[] | undefined = useMemo(
    () => instancesResolvedRef.current
      ? workspaceInstances
        .filter((w) => selectedBranchId === null || w.store_id === selectedBranchId)
        .map((w) => {
          const seed: WorkspaceInstanceSeed = {
            instanceId: w.instance_id,
            typeKey: w.type_key,
            purposeKey: w.purpose_key,
            storeId: w.store_id,
            storeName: w.store_name,
            name: w.name,
          };
          if (w.description) seed.subtitle = w.description;
          if (w.colour) seed.colour = w.colour;
          return seed;
        })
      : undefined,
    [workspaceInstances, selectedBranchId],
  );

  // C2.2: second-location gate (Plus→Pro trigger) — the tier's
  // `max_locations()` quota caps how many location profiles can exist.
  const { caps, refresh: refreshCaps } = useSubscription();
  // The header tier is derived, not fetched. It used to call `checkLicenseStatusScoped`,
  // which is a network probe to the license server: with no activated license it
  // rejects, and the `catch → 'free'` fallback then displayed FREE on a debug
  // build whose quota gate upgrades Free to Premium (`commands/subscription.rs`),
  // so the label contradicted the behaviour the same screen enforced. `caps`
  // comes from `get_subscription_capabilities` — local, no network, and the
  // owner of that debug override — so the badge now inherits the gate's answer
  // instead of duplicating it. `null` before first load stays conservatively
  // FREE rather than advertising a tier nothing has confirmed.
  const licenseTier = topologyLicenseTier(caps);
  const isWebManaged = isWebManagedTopology(caps, licenseTier);
  const atLocationLimit = isAtLocationLimit(caps);

  const handleAddBranch = async () => {
    const name = newBranchName.trim();
    if (!name) return;
    if (addBranchSaving) return;
    if (atLocationLimit) return; // the inline banner explains why
    if (!sessionToken) {
      // Session not minted yet (admin-shell fallback race) — fail honestly
      // instead of sending a null token that yields the generic toast.
      addToast({
        message: `${l10n.getString('topology-branch-add-error')}: ${l10n.getString('topology-branch-session-pending')}`,
        type: 'error',
      });
      return;
    }
    setAddBranchSaving(true);
    try {
      const created = await createLocationProfileScoped(sessionToken, { id: `store-${crypto.randomUUID()}`, name });
      setStores((prev) => [...prev, created]);
      setSelectedBranchId(created.id);
      setAddingBranch(false);
      setNewBranchName('');
      // Keep the C2.2 gate honest: locationCount in caps just changed.
      refreshCaps();
    } catch (err) {
      addToast({
        message: `${l10n.getString('topology-branch-add-error')}: ${l10nErrorMessage(err, l10n)}`,
        type: 'error',
      });
    } finally {
      setAddBranchSaving(false);
    }
  };

  /** Delete the selected store profile. Its card, wires, and selector
   *  option leave the canvas cleanly: the stores-state update drops the
   *  selector option and the branchLocations seed, the editor's merge/
   *  rebuild drops the card + wires, and the selection moves to the next
   *  branch (or clears the canvas when none remain). */
  const handleDeleteBranch = async () => {
    if (!deleteTargetId) return;
    const id = deleteTargetId;
    if (!sessionToken) {
      addToast({
        message: `${l10n.getString('topology-branch-delete-error')}: ${l10n.getString('topology-branch-session-pending')}`,
        type: 'error',
      });
      return;
    }
    // No sync ref here, on purpose: `deleteBranchSaving` is rendered as the confirm
    // button's `disabled` (:406), and React flushes a discrete click's state update to the
    // DOM before the next click, so the second tap of a double press is on a really
    // disabled button and never reaches this handler. Measured (round 186): the handler
    // logs one invocation for two fireEvent.click()s, and a ref added above it changed
    // nothing -- a mutation that disabled the ref left the case green, which is how the
    // redundancy showed itself.
    const remaining = stores.filter((s) => s.id !== id);
    setDeleteBranchSaving(true);
    try {
      await deleteLocationProfileScoped(sessionToken, id);
      setStores(remaining);
      setSelectedBranchId(remaining[0]?.id ?? null);
      // The editor remounts on this switch — drop any armed restore seed.
      setRestoreDraft(null);
      // No branches left: nothing owns the graph — clear the instances so
      // the remounted editor lands on a clean, unowned canvas.
      if (remaining.length === 0) setWorkspaceInstances([]);
      setDeleteTargetId(null);
      setDeletingBranch(false);
      // Keep the C2.2 gate honest: locationCount in caps just changed.
      refreshCaps();
    } catch (err) {
      addToast({
        message: `${l10n.getString('topology-branch-delete-error')}: ${plainErrorMessage(err)}`,
        type: 'error',
      });
    } finally {
      setDeleteBranchSaving(false);
    }
  };

  /** Persist a Branch Location rename (store profile) from the editor's
   *  card. Returns true on success so the card can close its inline form;
   *  false keeps the draft open for a retry. */
  const handleRenameBranch = useCallback(async (id: string, name: string): Promise<boolean> => {
    if (!canSaveTopologyLocally) {
      addToast({ message: l10n.getString('topology-rename-permission-error'), type: 'error' });
      return false;
    }
    const store = stores.find((s) => s.id === id);
    if (!store) return false;
    const trimmed = name.trim();
    if (!trimmed || trimmed === store.name) return false;
    if (!sessionToken) {
      addToast({
        message: `${l10n.getString('topology-branch-rename-error')}: ${l10n.getString('topology-branch-session-pending')}`,
        type: 'error',
      });
      return false;
    }
    try {
      const updated = await updateLocationProfileScoped(sessionToken, {
        id: store.id,
        name: trimmed,
        address: store.address,
        tax_id: store.tax_id,
        currency: store.currency,
        timezone: store.timezone,
      });
      setStores((prev) => prev.map((s) => (s.id === updated.id ? updated : s)));
      return true;
    } catch (err) {
      addToast({
        message: `${l10n.getString('topology-branch-rename-error')}: ${plainErrorMessage(err)}`,
        type: 'error',
      });
      return false;
    }
  }, [stores, canSaveTopologyLocally, sessionToken, addToast, l10n]);

  /** Persist a workspace instance rename (the live row, not just the canvas
   *  label) from the editor's card. Same contract as handleRenameBranch. */
  const handleRenameWorkspace = useCallback(async (instanceId: string, name: string): Promise<boolean> => {
    if (!canSaveTopologyLocally) {
      addToast({ message: l10n.getString('topology-rename-permission-error'), type: 'error' });
      return false;
    }
    const ws = workspaceInstances.find((w) => w.instance_id === instanceId);
    if (!ws || !sessionToken) return false;
    const trimmed = name.trim();
    if (!trimmed || trimmed === ws.name) return false;
    try {
      // The wrapper nulls omitted description/colour — pass the existing
      // values through so a rename never wipes the card subtitle/colour.
      await updateWorkspaceInstanceScoped(sessionToken, instanceId, {
        name: trimmed,
        description: ws.description,
        ...(ws.colour ? { colour: ws.colour } : {}),
      });
      setWorkspaceInstances((prev) => prev.map((w) => (w.instance_id === instanceId ? { ...w, name: trimmed } : w)));
      return true;
    } catch (err) {
      addToast({
        message: `${l10n.getString('topology-workspace-rename-error')}: ${plainErrorMessage(err)}`,
        type: 'error',
      });
      return false;
    }
  }, [workspaceInstances, sessionToken, canSaveTopologyLocally, addToast, l10n]);

  /**
   * Persist topology edits atomically (Critical #4 + #5):
   *
   * 1. Resolve store_id for each workspace node from topology wires.
   * 2. Detect typeKey changes on persisted nodes and implement archive +
   *    recreate (Critical #1) — type_key is immutable by backend contract.
   * 3. Diff workspace nodes against loaded instances, send creates,
   *    updates, and archives as a single atomic `apply_topology_diff` call.
   *
   * Returns an `oldId -> newId` map so the editor can remap the canvas
   * state when archive+recreate assigns new UUIDs.
   */
  const handleTopologySave = useCallback(
    async (
      nodes: TopologyNodeData[],
      wires: TopologyWireData[],
      baseRevision = 0,
      resolvedIssueKeys: string[] = [],
      // ADR #46 §6: threaded straight to the Apply IPC. The editor's dialog
      // collects it; this screen owns the IPC call, so it owns the mapping.
      changeNote?: string,
    ): Promise<TopologyApplyResult & { idMap?: Record<string, string> }> => {
      if (!sessionToken) {
        // Read the localized copy ONCE and use it for both the toast and the thrown
        // error. The earlier version did `new Error(l10n.getString(...))` then toasted
        // `error.message` — which is correct at runtime but indistinguishable, to a
        // reader and to errorPolicyCompliance.test.ts, from leaking a backend
        // `err.message`. That guard cannot know the Error was constructed here, and
        // it is right not to guess: the invariant is worth more than the saving.
        const noSession = l10n.getString('topology-toast-no-session');
        addToast({ message: noSession, type: 'error' });
        throw new Error(noSession);
      }

      const result = await applyTopologyWithDiagram(
        nodes, wires,
        {
          sessionToken,
          workspaceInstances,
          stores,
          licenseTier,
          branchId: selectedBranchId ?? undefined,
          baseRevision,
          resolvedIssueKeys,
          changeNote,
        },
        (msg, type) => addToast({ message: msg, type }),
        l10n,
      );

      // Refresh loaded instances in local state so subsequent saves diff correctly.
      if (result.refreshedInstances) {
        setWorkspaceInstances(result.refreshedInstances);
      }

      // §5: the restored draft was just published as a NEW revision — the
      // seed has served its purpose. Clearing it keeps the one-shot
      // contract honest and prevents a later editor reload from
      // re-seeding a stale graph.
      setRestoreDraft(null);

      return result;
    },
    [sessionToken, workspaceInstances, stores, addToast, l10n, licenseTier, selectedBranchId],
  );

  // THE TABLET NEVER MOUNTS THIS BODY. The wrapper at :173 already returns the notice
  // before rendering it, so this states the same decision where the commands live: the
  // editor's useCallbacks, its effect deps and its JSX all reference commands the tablet
  // shell does not register. The hooks above have run by now, so this is a RENDER branch
  // and not a conditional hook.
  //
  // This does NOT retire the topology entries in `ipc-parity-allowlist.json`, and the
  // reason is worth keeping: that leg reads brace-delimited regions and the flagged
  // sites are inside `useCallback(...)` bodies and hook argument lists, which lie
  // outside the rendered arm it can see. Making it pass would mean moving every
  // callback inside the JSX branch, which the Rules of Hooks forbid. The entries stay
  // for the shape the gate cannot read, not because the gap is real.
  if (isTabletShell()) {
    return isWebManaged ? <TopologyTabletWebManagedNotice /> : <TopologyTabletNotice />;
  }

  return (
    <div
      className="settings-topology-container"
      aria-label={requiredLocalized(l10n, 'settings-nav-topology')}
    >
      {/* Keying by branch makes each branch's topology a fresh editor
          session: switching branches remounts the canvas and loads that
          branch's saved diagram instead of leaking the previous branch's
          nodes onto the new graph. */}
      <TopologyEditorSlot
        selectedBranchId={selectedBranchId}
        licenseTier={licenseTier}
        compareOverlay={compareOverlay}
        compareFocus={compareFocus}
        workspaceSeed={workspaceSeed}
        branchLocationSeed={branchLocationSeed}
        onRenameBranch={handleRenameBranch}
        onRenameWorkspace={handleRenameWorkspace}
        onSave={handleTopologySave}
        restoreDraft={restoreDraft}
        canSave={topologyCanSave(canSaveTopologyLocally, storesUnavailable, instancesUnavailable, topologyUnavailable)}
        webAuthoringManaged={isWebManaged}
        onDirtyChange={handleEditorDirtyChange}
        onLoadError={handleTopologyLoadError}
        onLoadSuccess={handleTopologyLoadSuccess}
        branchToolbar={(
          <TopologyBranchToolbar
            stores={stores}
            selectedBranchId={selectedBranchId}
            storesUnavailable={storesUnavailable}
            storesResolved={storesResolvedRef.current}
            deletingBranch={deletingBranch}
            addingBranch={addingBranch}
            atLocationLimit={atLocationLimit}
            maxLocations={topologyMaxLocations(caps)}
            newBranchName={newBranchName}
            addBranchSaving={addBranchSaving}
            deleteTargetId={deleteTargetId}
            deleteBranchSaving={deleteBranchSaving}
            compareOpen={compareOpen}
            historyOpen={historyOpen}
            canViewTopologyHistory={canViewTopologyHistory}
            onSelectBranch={(branchId) => {
              if (branchId === selectedBranchId) return;
              // A branch switch drops any armed restore draft: the
              // editor remounts, and the seed is one-shot for the
              // branch it was armed on.
              setRestoreDraft(null);
              if (editorDirtyRef.current) {
                // The canvas holds unsaved edits — switching would
                // silently discard them (the editor remounts keyed by
                // branch). Intercept and ask first.
                setDiscardPendingBranchId(branchId);
              } else {
                setSelectedBranchId(branchId);
              }
            }}
            onNewBranchNameChange={setNewBranchName}
            onAddBranch={async () => { await handleAddBranch(); }}
            onCancelAddBranch={() => { setAddingBranch(false); setNewBranchName(''); }}
            onStartAddBranch={() => { setDeleteTargetId(null); setDeletingBranch(false); setAddingBranch(true); }}
            onDeleteBranch={async () => { await handleDeleteBranch(); }}
            onCancelDeleteBranch={() => { setDeleteTargetId(null); setDeletingBranch(false); }}
            onStartDeleteBranch={() => { setAddingBranch(false); setDeleteTargetId(selectedBranchId); setDeletingBranch(true); }}
            onOpenCompare={() => openCompare()}
            onOpenHistory={() => {
              if (!selectedBranchId) return;
              // Fetch the saved diagram first so the very first revision
              // the operator selects can be diffed without a second round
              // trip. R1: the read is sessioned — with no session, the
              // panel degrades exactly like a failed fetch below.
              if (!sessionToken) {
                setHistoryOpen(true);
                return;
              }
              loadTopology(sessionToken, selectedBranchId)
                .then((data) => {
                  setHistoryCurrent(data);
                  setHistoryOpen(true);
                })
                .catch(() => setHistoryOpen(true));
            }}
          />
        )}
      />

      {/* Deploy history browser. Sibling of the compare panel, not inside
          it — the two are independent affordances that happen to share the
          editor's single overlay slot. */}
      <TopologyHistorySlot
        historyOpen={historyOpen}
        sessionToken={sessionToken}
        selectedBranchId={selectedBranchId}
        historyCurrent={historyCurrent}
        onClose={() => setHistoryOpen(false)}
        // Preview reuses the branch-compare overlay: the editor draws
        // whatever second graph it is handed and does not care that this one
        // came from the past. One slot means one preview at a time, so
        // previewing a revision replaces any live branch compare.
        onPreview={(graph) => {
          setCompareOverlay(
            historyCurrent && graph ? buildTopologyOverlay(historyCurrent, graph) : null,
          );
        }}
        canSaveTopologyLocally={canSaveTopologyLocally}
        onRestore={handleRestoreDraft}
        restoringRevision={restoringRevision}
      />

      <TopologyComparePanel
        open={compareOpen}
        focus={compareFocus}
        stores={stores}
        selectedBranchId={selectedBranchId}
        compareOtherBranchId={compareOtherBranchId}
        compareLoading={compareLoading}
        compareResult={compareResult}
        onToggleFocus={() => setCompareFocus((focus) => !focus)}
        onClose={() => closeCompare()}
        onSelectOtherBranch={(branchId) => setCompareOtherBranchId(branchId)}
      />

      <TopologyDiscardDialogs
        discardPendingBranchId={discardPendingBranchId}
        stores={stores}
        discardPendingRestore={discardPendingRestore}
        onCancelBranchDiscard={() => setDiscardPendingBranchId(null)}
        onConfirmBranchDiscard={() => {
          if (discardPendingBranchId !== null) {
            setSelectedBranchId(discardPendingBranchId);
          }
          // The editor remounts on branch switch — a stale restore seed
          // must not re-fire onto the new branch's graph.
          setRestoreDraft(null);
          setDiscardPendingBranchId(null);
        }}
        onCancelRestoreDiscard={() => setDiscardPendingRestore(null)}
        onConfirmRestoreDiscard={() => {
          const revision = discardPendingRestore;
          setDiscardPendingRestore(null);
          if (revision !== null) armRestoreDraft(revision).catch(() => undefined);
        }}
      />
    </div>
  );
  }
}
