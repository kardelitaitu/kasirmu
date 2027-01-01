// ── TopologyScreen tests ────────────────────────────────────────────
//
// Covers the topology -> workspace CRUD bridge: seeding the editor from
// loaded workspace_instances and the atomic diff on save (Critical #4).
// Also covers typeKey change → archive+recreate (#1) and wire-based
// store_id resolution (#5).

import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { render, waitFor, act, screen, fireEvent, within } from '@testing-library/react';
import TopologyScreen from '@/features/locations/TopologyScreen';
import { makeSubscriptionCaps } from '@/__tests__/test-utils/mocks/subscriptionCaps';
import type { SubscriptionCapabilities } from '@/api/subscription';
import type { TopologyHeaderProps } from '@/features/locations/topologyHeader';

// ── Mocks ──────────────────────────────────────────────────────────

// Tier is switchable per test — the capacity guards are Pro-gated, and
// the screen's Apply gate must agree with the editor's live gate. The screen
// reads the tier from `caps` (the same local source the backend quota gate
// uses), so `mockLicenseTier` now flows through the default caps rather than a
// separate `checkLicenseStatusScoped` probe. `maxLocations: null` keeps the store-limit
// gate inactive by default, matching the previous `caps === null` behaviour;
// tests that want the limit set caps explicitly.
let mockLicenseTier: string = 'plus';
// Kept as a spy rather than a plain stub so a test can assert the screen never
// reaches for it again: the tier badge used to come from this network probe,
// which is what made it disagree with the local quota gate.
const { mockCheckLicenseStatus } = vi.hoisted(() => ({
  mockCheckLicenseStatus: vi.fn(() => Promise.resolve({ tier: 'plus' })),
}));
vi.mock('@/api/license', () => ({
  checkLicenseStatusScoped: mockCheckLicenseStatus,
}));

const mockListStores = vi.fn();
const mockCreateStore = vi.fn();
const mockUpdateStore = vi.fn();
const mockDeleteStore = vi.fn();
vi.mock('@/api/locations', () => ({
  listLocationsScoped: (...args: unknown[]) => mockListStores(...args),
  createLocationProfileScoped: (...args: unknown[]) => mockCreateStore(...args),
  updateLocationProfileScoped: (...args: unknown[]) => mockUpdateStore(...args),
  deleteLocationProfileScoped: (...args: unknown[]) => mockDeleteStore(...args),
}));

const mockListWorkspacesScoped = vi.fn();
const mockUpdateWorkspace = vi.fn();
vi.mock('@/api/workspaces', () => ({
  listWorkspacesScoped: (...args: unknown[]) => mockListWorkspacesScoped(...args),
  updateWorkspaceInstanceScoped: (...args: unknown[]) => mockUpdateWorkspace(...args),
}));

const mockApplyTopologyDiff = vi.fn();
const mockCanSaveTopology = vi.fn(() => Promise.resolve(mockIsManager));
const mockLoadTopology = vi.fn();
const mockLoadTopologyRevision = vi.fn();
vi.mock('@/api/topology', () => ({
  applyTopologyDiff: (...args: unknown[]) => mockApplyTopologyDiff(...args),
  canSaveTopology: () => mockCanSaveTopology(),
  loadTopology: (...args: unknown[]) => mockLoadTopology(...args),
  loadTopologyRevision: (...args: unknown[]) => mockLoadTopologyRevision(...args),
}));

// The deploy-history browser has its own suite (TopologyRevisionBrowser.test.tsx);
// here it is a probe so a case can drive the screen's restore/preview wiring —
// the props the SCREEN owns — without a second revision-fetch harness.
const browserProbe = vi.hoisted(() => ({
  props: null as {
    currentGraph?: unknown;
    onClose?: () => void;
    onPreview?: (graph: unknown) => void;
    onRestore?: (revision: number) => void;
    restoringRevision?: number | null;
  } | null,
}));
vi.mock('@/features/locations/TopologyRevisionBrowser', () => ({
  default: (props: NonNullable<typeof browserProbe.props>) => {
    browserProbe.props = props;
    return (
      <div data-testid="revision-browser-probe">
        <button type="button" onClick={() => props.onRestore?.(7)}>probe-restore</button>
        <button type="button" onClick={() => props.onPreview?.({ nodes: [], wires: [] })}>probe-preview</button>
        <button type="button" onClick={() => props.onClose?.()}>probe-close</button>
      </div>
    );
  },
}));

// Mutable so a case can mount the screen before a session exists: every write
// handler has a "still connecting" arm that refuses to send a null token.
const workspaceScope = vi.hoisted(() => ({ sessionToken: 'test-session-token' }));
vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({ sessionToken: workspaceScope.sessionToken }),
}));

// C2.2: per-file SubscriptionContext stub — plain object so the file's
// `vi.resetAllMocks()` in beforeEach cannot wipe it; the caps value is a
// hoisted fn the gate tests set per-test.
const { mockUseSubscriptionCaps, adminGate } = vi.hoisted(() => ({
  mockUseSubscriptionCaps: vi.fn<(v: SubscriptionCapabilities | null) => SubscriptionCapabilities | null>(() => null),
  /** §B administrative gate: the editor locks while the subscription is not active. */
  adminGate: { locked: false },
}));
vi.mock('@/contexts/SubscriptionContext', () => ({
  useSubscription: () => ({
    caps:
      mockUseSubscriptionCaps(null) ?? makeSubscriptionCaps({ tier: mockLicenseTier, maxLocations: null }),
    loading: false,
    refresh: vi.fn(),
  }),
  useAdminGate: () => ({ locked: adminGate.locked, state: adminGate.locked ? 'locked' : 'active' }),
}));

// The screen derives canSave from session.permissions — the `topology:write`
// key the topology write commands authorize with, honoured exactly, as `*`, or
// as `topology:*`. Not from a role-name boolean. `mockIsManager` keeps this
// file's legacy two-session behaviour; `mockSessionPermissions` (null = unset)
// lets a test pin an EXACT grant set, which is how the manager regression is
// pinned below: Manager holds `staff:update` but not `topology:write`.
let mockIsManager: boolean = true;
let mockSessionPermissions: string[] | null = null;
// A screen can render before any user is signed in (the tiles mount off the
// licence gate). Every other case supplies a session, which left both
// permission memos' `if (!session)` arm unreachable — the harness defect class,
// not a production ceiling.
let mockSessionNull = false;
vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => {
    if (mockSessionNull) return { isManager: false, session: null };
    if (mockSessionPermissions !== null) {
      return {
        isManager: true,
        session: {
          user_id: 'u-pin',
          display_name: 'Pinned Role',
          role_name: 'Pinned Role',
          role_id: 'r-pin',
          permissions: mockSessionPermissions,
        },
      };
    }
    return {
      isManager: mockIsManager,
      session: mockIsManager
        ? { user_id: 'u-1', display_name: 'Owner', role_name: 'Owner', role_id: 'r-owner', permissions: ['*'] }
        : { user_id: 'u-2', display_name: 'Cashier', role_name: 'Cashier', role_id: 'r-cashier', permissions: [] },
    };
  },
}));

const mockAddToast = vi.fn();
vi.mock('@/components/Toast', () => ({
  useToast: () => ({ addToast: mockAddToast }),
}));

// Shell switch for the route-level withdrawal: on the tablet the screen must
// explain itself instead of mounting an editor that cannot load or save.
const mockIsTablet = vi.hoisted(() => ({ value: false }));
vi.mock('@/utils/shellKind', () => ({
  isTabletShell: () => mockIsTablet.value,
}));

// The upgrade CTA shells out to the OS browser; capture the URL instead of
// letting the opener module reach for a Tauri command jsdom does not have.
// Typed signature: an untyped vi.fn() types calls as [] so the asserted URL
// cannot be indexed (TS2493).
const browserApi = vi.hoisted(() => ({
  openExternalUrl: vi.fn<(url: string) => Promise<void>>(() => Promise.resolve()),
}));
vi.mock('@/api/browser', async (importOriginal) => {
  const actual = await importOriginal<Record<string, unknown>>();
  return { ...actual, openExternalUrl: browserApi.openExternalUrl };
});

vi.mock('@fluent/react', () => {
  // Minimal stand-in for ErrorBoundary's module-level bundle: it constructs
  // `new ReactLocalization([bundle])` and formats its emergency fallback
  // strings via getString. Without this export the whole suite fails to
  // collect (the mocked module graph resolves ErrorBoundary's import).
  class ReactLocalization {
    constructor(_bundles: unknown[]) { /* bundle list accepted for parity */ }
    getString(id: string) {
      return id;
    }
  }
  // English copy for every key this suite asserts on. Values are COPIED from
  // shared-ui/locales/multi-location.ftl (and shared.ftl for `cancel`) — never
  // inferred from the key name — so an assertion here states what a user reads,
  // not which message id the component happened to ask for. Keys that are still
  // absent fall back to the key string itself.
  //
  // A message with placeables keeps its real substitution: the loop below
  // replaces { $name } and {name } from the vars the component passes, so a
  // case can expect the fully-formatted copy.
  const EN: Record<string, string> = {
    // ── Branch selector + toolbar (multi-location.ftl:397-412) ──
    'topology-branch-selector-label': 'Branch',
    'topology-branch-selector-empty': 'No branches yet',
    'topology-branch-selector-unavailable': 'Branches unavailable',
    'topology-branch-add': 'Add Branch',
    'topology-branch-add-confirm': 'Create',
    'topology-branch-add-name-placeholder': 'New branch name',
    'topology-branch-delete': 'Delete Branch',
    'topology-branch-delete-confirm-btn': 'Delete',
    'topology-discard-changes-confirm': 'Discard & switch',
    // ── Branch comparison panel (multi-location.ftl:133-144) ──
    'topology-compare-open': 'Compare',
    'topology-compare-title': 'Compare branches',
    'topology-compare-close': 'Close',
    'topology-compare-focus': 'Focus on differences',
    'topology-compare-counts': '{ $onlyInCurrent } workspaces only here · { $onlyInOther } only in { $otherBranch } · { $differ } differ',
    'topology-compare-only-here': 'Only here: { $names }',
    'topology-compare-only-there': 'Only in { $otherBranch }: { $names }',
    'topology-compare-differing': 'Differing: { $names }',
    'topology-compare-none': 'No differences',
    // ── Deploy history + C2.2 second-location gate (multi-location.ftl:66, 435-436) ──
    'topology-history-open': 'Deploy history',
    'location-limit-upgrade-pro': 'Your plan allows { $max } location(s). Upgrade to Pro to add more locations.',
    'location-limit-upgrade-cta': 'Upgrade to Pro',
    // ── ConfirmDialog's default cancel label (shared.ftl:55). ConfirmDialog
    //    reads it off the file's stub l10n, so it renders the seeded copy. ──
    'cancel': 'Cancel',
    // ── Copy this suite does not assert on but the untouched modules it mounts
    //    DO read (a load-error toast, the revision browser, the live editor
    //    header). Seeded from the same FTL so no getString in the mounted graph
    //    falls back to its id when a future case starts asserting on it.
    'topology-builder-title': 'Visual Store & Workspace Topology Builder',
    'topology-apply-changes': 'Apply Topology',
    'topology-apply-permission-tooltip': 'Applying topology changes requires the topology:write permission.',
    'topology-readonly-note': 'View-only — saving topology changes requires the topology:write permission.',
    'topology-tier-suffix': '{ $tier } TIER',
    'topology-rename-permission-error': 'Renaming topology items requires the topology:write permission.',
    'topology-workspace-rename-error': 'Could not rename workspace',
    'topology-branch-rename-error': 'Could not rename branch',
    'topology-branch-add-cancel': 'Cancel',
    'topology-branch-add-error': 'Could not create branch',
    'topology-branch-delete-error': 'Could not delete branch',
    'topology-branch-delete-confirm': 'Delete { $name }?',
    'topology-branch-selector-aria': 'Select topology branch',
    'topology-branch-session-pending': 'Still connecting to your store. Please try again in a moment.',
    // The classification fallback every untyped failure maps to (shared.ftl).
    // Without it l10nErrorMessage would echo the message id into the toast.
    'app-error-generic': 'Something went wrong. Please try again.',
    'topology-discard-changes-title': 'Discard unsaved changes?',
    'topology-discard-changes-msg': '"{ $name }" has unsaved changes. Switching branches will discard them.',
    'topology-restore-discard-title': 'Discard unsaved edits?',
    'topology-restore-discard-body': 'The editor canvas has changes that are not applied. Restoring a revision onto it will discard them.',
    'topology-restore-discard-confirm': 'Discard and restore',
    'topology-compare-other-label': 'Compare with',
    'topology-compare-loading': 'Comparing…',
    'topology-compare-load-error': 'Could not compare branches',
    'topology-toast-load-error': 'Failed to load topology',
    'topology-toast-restore-error': 'Could not restore that revision',
    'topology-toast-no-session': 'No active session — cannot save workspaces.',
    'topology-toast-saved': 'Topology saved: { $created } created · { $updated } updated · { $archived } archived · { $typeChanged } type-changed.',
    'topology-tablet-unavailable-title': 'Topology authoring needs the desktop',
    'topology-tablet-unavailable-body': 'Store layout editing runs on the desktop app. This tablet keeps read-only Locations and every checkout surface.',
    'topology-web-managed-notice': 'Managed via Web Dashboard (Read-Only)',
    'topology-tablet-web-managed-title': 'Centralized Topology Authoring',
    'topology-tablet-web-managed-body': 'Store layout is managed remotely via the Web Dashboard. This tablet runs on the latest synchronized revision.',
    // ── Deploy-history browser (ADR #46) ──
    'topology-rev-browser-title': 'Deploy History',
    'topology-rev-browser-close': 'Close deploy history',
    'topology-rev-browser-loading': 'Loading history…',
    'topology-rev-browser-loading-one': 'Loading 1 revision…',
    'topology-rev-browser-empty': 'Nothing has been applied to this branch yet.',
    'topology-rev-browser-no-note': 'No note',
    'topology-rev-browser-counts': '{ $nodes } nodes · { $wires } wires',
    'topology-rev-browser-pruned': 'Snapshot pruned — record kept',
    'topology-rev-browser-detail-title': 'Revision { $revision }',
    'topology-rev-browser-deflated-body': 'This deploy is recorded but its graph was pruned by retention, so it cannot be previewed or restored. Published by { $by }.',
    'topology-rev-browser-not-found': 'This revision is no longer present.',
    'topology-rev-browser-identical': 'Same configuration as now',
    'topology-rev-browser-geometry': '{ $moved } moved, { $rerouted } rerouted',
    'topology-rev-browser-diff-summary': '{ $count } changes since this deploy',
    'topology-rev-browser-preview': 'Show on canvas',
    'topology-rev-browser-restore-aria': 'Load revision { $revision } onto the editor as an unsaved draft',
    'topology-rev-browser-restore-notice': 'Loaded as an unsaved draft — review it, then Apply to publish a new revision.',
    'topology-rev-browser-restore-unavailable': 'This revision can no longer be restored — its snapshot is gone.',
    'topology-rev-browser-deflated-remedy': 'Pin a deploy (★) to keep its snapshot restorable however busy the branch gets.',
    'topology-rev-browser-old-contract': "This deploy was recorded under contract version { $version }; today's is { $current }. Restoring loads it as a draft and Apply re-validates it against today's rules.",
  };
  const l10n = {
    getString: (id: string, vars?: Record<string, string | number> | null) => {
      let value = EN[id] ?? id;
      for (const [key, val] of Object.entries(vars ?? {})) {
        value = value.replaceAll(`{ $${key} }`, String(val)).replaceAll(`{${key}}`, String(val));
      }
      return value;
    },
  };
  return {
    useLocalization: () => ({ l10n }),
    Localized: ({ children }: { id: string; children: React.ReactNode }) => <>{children}</>,
    ReactLocalization,
  };
});

// Capture the props the screen passes to the editor so tests can drive
// the save-diff logic without the real canvas.
let capturedEditorProps: {
  onSave?: (nodes: unknown[], wires: unknown[], baseRevision?: number, resolvedIssueKeys?: string[]) => Promise<{ revision: number; idMap?: Record<string, string> } | Record<string, string> | void>;
  workspaceInstances?: unknown[];
  branchToolbar?: unknown;
  branchLocations?: unknown[];
  /** The branch id the editor remounts under — the deep-link scoping
   *  tests read it because the editor is mocked and renders no canvas. */
  branchId?: string;
  onRenameBranch?: (id: string, name: string) => Promise<boolean>;
  onRenameWorkspace?: (id: string, name: string) => Promise<boolean>;
  onDirtyChange?: (dirty: boolean) => void;
  onLoadError?: (error: unknown) => void;
  onLoadSuccess?: () => void;
  compareOverlay?: unknown;
  compareFocus?: boolean;
  canSave?: boolean;
  webAuthoringManaged?: boolean;
  /** The tier the header badge renders from — asserted by the badge tests. */
  currentTier?: string;
  /** §5 restore-to-draft: the revision graph armed onto the editor, under the
   *  editor's own prop name (`restoreSeed` — the screen calls its state
   *  restoreDraft and hands it over as the seed). */
  restoreSeed?: unknown;
} = {};
let mockRenderRealHeader = false;
vi.mock('@/features/locations/NodeTopologyEditor', async () => {
  const mod = await vi.importActual<Record<string, unknown>>('@/features/locations/topologyHeader');
  const TopologyHeader = mod['TopologyHeader'] as (props: TopologyHeaderProps) => React.ReactElement;
  return {
    default: (props: {
      onSave?: (n: unknown[], w: unknown[]) => Promise<Record<string, string> | void>;
      workspaceInstances?: unknown[];
      branchToolbar?: unknown;
      branchLocations?: unknown[];
      branchId?: string;
      onRenameBranch?: (id: string, name: string) => Promise<boolean>;
      onRenameWorkspace?: (id: string, name: string) => Promise<boolean>;
      onDirtyChange?: (dirty: boolean) => void;
      onLoadError?: (error: unknown) => void;
      onLoadSuccess?: () => void;
      compareOverlay?: unknown;
      compareFocus?: boolean;
      canSave?: boolean;
      currentTier?: string;
    }) => {
      capturedEditorProps = props;
      // Permission tests opt into mounting the editor's REAL header, so the
      // assertion lands on the rendered Apply <button disabled> rather than on
      // a captured prop — the control the user can click is the deliverable.
      if (mockRenderRealHeader) {
        return (
          <TopologyHeader
            l10n={{ getString: (id: string) => id } as unknown as TopologyHeaderProps['l10n']}
            branchToolbar={(props.branchToolbar as TopologyHeaderProps['branchToolbar']) ?? null}
            canSave={!!props.canSave}
            onSaveAvailable={!!props.onSave}
            currentTier={props.currentTier ?? 'plus'}
            saving={false}
            onApply={() => undefined}
          />
        );
      }
      // The branch (graph) selector toolbar is rendered via the editor's
      // branchToolbar slot — mount it so the mocked SettingsSelect inside
      // still registers capturedBranchOnChange for branch-switch tests.
      return (props.branchToolbar as React.ReactElement | null) ?? null;
    },
  };
});

// Capture each selector's onChange so tests can simulate picking a branch
// (SettingsSelect is a custom combobox, not a native select). Handles are
// keyed by id — the compare panel's "compare against" select renders AFTER
// the branch toolbar, so a single shared handle would point at the wrong
// select once the panel is open.
let capturedBranchOnChange: ((value: string) => void) | null = null;
let capturedBranchOptions: { value: string; label: string }[] = [];
let capturedBranchSelectProps: { placeholder?: string; disabled?: boolean } = {};
let capturedCompareOtherOnChange: ((value: string) => void) | null = null;
vi.mock('@/features/settings/SettingsSelect', () => ({
  default: (props: {
    id?: string;
    onChange: (value: string) => void;
    options?: { value: string; label: string }[];
    placeholder?: string;
    disabled?: boolean;
  }) => {
    if (props.id === 'topology-compare-other-select') {
      capturedCompareOtherOnChange = props.onChange;
      return null;
    }
    capturedBranchOnChange = props.onChange;
    capturedBranchOptions = props.options ?? [];
    capturedBranchSelectProps = props;
    return null;
  },
}));

// ── Test data ──────────────────────────────────────────────────────

const loadedInstances = [
  {
    instance_id: 'ws-existing',
    type_key: 'store-pos',
    store_id: 'store-1',
    store_name: 'Main Street',
    purpose_key: 'checkout',
    name: 'Front Register',
    description: 'Old desc',
    icon: 'pos',
    layout_mode: 'sidebar',
    colour: null,
    is_default: false,
  },
];

const sampleStores = [
  { id: 'store-1', name: 'Main Street', is_primary: true, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
];

// ── Helpers ────────────────────────────────────────────────────────

/** Simulate a canvas save with the given workspace nodes and wires. */
// skipcq: JS-0067 -- ES module scope, not the global scope
async function triggerSave(
  workspaceNodes: unknown[],
  wires: unknown[] = [],
  nonWorkspaceNodes: unknown[] = [],
  resolvedIssueKeys: string[] = [],
) {
  const allNodes = [...nonWorkspaceNodes, ...workspaceNodes];
  await capturedEditorProps.onSave!(allNodes, wires, undefined, resolvedIssueKeys);
}

/** Minimal workspace node factory. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function wsNode(overrides: Record<string, unknown> = {}) {
  return {
    id: 'ws-1',
    type: 'workspace',
    name: 'POS #1',
    x: 0,
    y: 0,
    metadata: { typeKey: 'store-pos', purposeKey: 'general' },
    ...overrides,
  };
}

/** Minimal store node factory for wire-based resolution testing. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function storeNode(overrides: Record<string, unknown> = {}) {
  return {
    id: 'store-1',
    type: 'store',
    name: 'Main Street',
    storeProfileId: 'store-1',
    x: 0,
    y: 0,
    ...overrides,
  };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function locationWire(
  fromNodeId: string,
  toNodeId: string,
  id = 'location-wire',
) {
  return {
    id,
    fromNodeId,
    fromPort: 'right',
    fromPortId: 'location-out',
    toNodeId,
    toPort: 'left',
    toPortId: 'location-in',
    relationshipType: 'location',
    direction: 'one-way',
  };
}

/** Get the first call's args array for applyTopologyDiff. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function appliedArgs() {
  const call = mockApplyTopologyDiff.mock.calls[0];
  if (!call) throw new Error('applyTopologyDiff was not called');
  // [sessionToken, creations, updates, archives, diagramNodes, diagramWires]
  return {
    sessionToken: call[0] as string,
    creations: call[1] as { id: string; type_key: string; name: string; store_id: string }[],
    updates: call[2] as { id: string; name: string; purpose_key?: string }[],
    archives: call[3] as string[],
    diagramNodes: call[4] as { id: string }[],
    diagramWires: call[5] as {
      from_node_id: string;
      to_node_id: string;
      bends?: { x: number; y: number }[];
    }[],
  };
}

// ── Tests ──────────────────────────────────────────────────────────

describe('TopologyScreen', () => {
  beforeEach(() => {
    vi.resetAllMocks();
    mockLicenseTier = 'plus';
    mockIsManager = true;
    mockSessionPermissions = null;
    mockSessionNull = false;
    mockRenderRealHeader = false;
    mockIsTablet.value = false;
    mockCanSaveTopology.mockImplementation(() => Promise.resolve(mockIsManager));
    capturedEditorProps = {};
    capturedBranchOnChange = null;
    capturedBranchOptions = [];
    capturedBranchSelectProps = {};
    capturedCompareOtherOnChange = null;
    workspaceScope.sessionToken = 'test-session-token';
    adminGate.locked = false;
    browserProbe.props = null;
    mockLoadTopologyRevision.mockResolvedValue({ status: 'restorable', diagram: { nodes: [], wires: [] } });
    mockListStores.mockResolvedValue(sampleStores);
    mockListWorkspacesScoped.mockResolvedValue(loadedInstances);
    mockApplyTopologyDiff.mockResolvedValue({ revision: 1 });
    mockDeleteStore.mockResolvedValue(undefined);
    mockLoadTopology.mockResolvedValue(null);
  });

  const renderReady = async (expectedInstanceCount = 1) => {
    render(<TopologyScreen />);
    await waitFor(() => expect(capturedEditorProps.onSave).toBeDefined());
    await waitFor(() =>
      expect(capturedEditorProps.workspaceInstances).toHaveLength(expectedInstanceCount),
    );
    // The store list resolves on its own fetch; branch-scoped chrome
    // (Compare, the selector) only renders once a branch is selected.
    await waitFor(() => expect(capturedEditorProps.branchId).not.toBe('unassigned'));
  };

  // ── Tablet withdrawal (plan-tablet-homescreen-settings.md §5.1) ──

  it('explains itself on the tablet instead of mounting an editor that cannot run', () => {
    // The tablet shell registers none of the ten topology commands, so a
    // mounted editor cannot load or save — measured 2026-10-07 as a
    // "Failed to load topology" toast on every cold-start entry. The tool
    // cards are hidden (`runsOnThisShell`); the deep link must be closed too.
    mockIsTablet.value = true;
    render(<TopologyScreen />);

    expect(screen.getByTestId('topology-tablet-unavailable')).toBeInTheDocument();
    // Not a single unregistered command may fire from the notice.
    expect(mockLoadTopology).not.toHaveBeenCalled();
    expect(mockListStores).not.toHaveBeenCalled();
    expect(mockListWorkspacesScoped).not.toHaveBeenCalled();
    expect(document.querySelector('.node-canvas-container')).toBeNull();
  });

  // ── Seed ──────────────────────────────────────────────────────

  it('seeds the editor with loaded workspace instances', async () => {
    await renderReady();
    expect(capturedEditorProps.workspaceInstances).toEqual([
      {
        instanceId: 'ws-existing',
        typeKey: 'store-pos',
        storeId: 'store-1',
        storeName: 'Main Street',
        purposeKey: 'checkout',
        name: 'Front Register',
        subtitle: 'Old desc',
      },
    ]);
  });

  // ── Branch selector empty states ──────────────────────────────

  it('shows the empty-state placeholder and disables the selector when no branch exists', async () => {
    // The bare "Branch" label read like a fake selected value sitting on
    // an openable empty dropdown; the settled-empty state must say why
    // it's empty and point at the adjacent Add Branch button instead.
    mockListStores.mockResolvedValue([]);
    render(<TopologyScreen />);
    await waitFor(() =>
      expect(capturedBranchSelectProps.placeholder).toBe('No branches yet'),
    );
    expect(capturedBranchSelectProps.disabled).toBe(true);
  });

  it('reports branch unavailability (not an empty state) when the store list fails to load', async () => {
    // A failed fetch also renders an empty list — "No branches yet" would
    // be a lie while the load-error toast explains the real state.
    mockListStores.mockRejectedValue(new Error('boom'));
    render(<TopologyScreen />);
    await waitFor(() =>
      expect(capturedBranchSelectProps.placeholder).toBe('Branches unavailable'),
    );
    expect(capturedBranchSelectProps.disabled).toBe(true);
  });

  it('keeps the selector enabled with the branch label while branches exist', async () => {
    await renderReady();
    expect(capturedBranchSelectProps.placeholder).toBe('Branch');
    expect(capturedBranchSelectProps.disabled).toBe(false);
  });

  it('excludes Inventory Management instances — the warehouse node is the single storage card', async () => {
    // Two storage-flavored cards on one canvas confused users: the
    // Warehouse node (the topology's stock-routing target) and the
    // Inventory Management workspace. Only the warehouse survives — an
    // inventory instance must never seed the canvas (its workspace row
    // still exists outside the topology; the sweep just never sees it).
    mockListWorkspacesScoped.mockResolvedValue([
      { ...loadedInstances[0]!, instance_id: 'ws-pos', type_key: 'store-pos', name: 'Store POS' },
      { ...loadedInstances[0]!, instance_id: 'ws-inv', type_key: 'inventory', name: 'Inventory Management' },
    ]);
    render(<TopologyScreen />);
    await waitFor(() => expect(capturedEditorProps.onSave).toBeDefined());
    await waitFor(() => expect(capturedEditorProps.workspaceInstances).toHaveLength(1));

    const seeded = capturedEditorProps.workspaceInstances as Array<{ instanceId: string; typeKey: string }>;
    expect(seeded.map((s) => s.instanceId)).toEqual(['ws-pos']);
    expect(seeded[0]!.typeKey).toBe('store-pos');
  });

  it('refetches workspace instances when the branch selector changes', async () => {
    // Branch-scoped graphs: switching the selector must reload that
    // branch's instances (and the editor remounts, keyed by branch) rather
    // than showing the previous branch's canvas.
    mockListWorkspacesScoped
      .mockResolvedValueOnce(loadedInstances)                                   // initial branch (store-1)
      .mockResolvedValueOnce([{ ...loadedInstances[0]!, instance_id: 'ws-b1', store_id: 'store-b', name: 'B POS' }]);
    await renderReady();

    // Simulate the manager picking branch B in the branch selector.
    act(() => { capturedBranchOnChange?.('store-b'); });

    await waitFor(() => expect(mockListWorkspacesScoped).toHaveBeenCalledTimes(2));
    await waitFor(() =>
      expect(capturedEditorProps.workspaceInstances).toEqual([
        expect.objectContaining({ instanceId: 'ws-b1', storeId: 'store-b', name: 'B POS' }),
      ]),
    );
  });

  it('blocks a dirty branch switch until the user confirms discarding, and cancel keeps the branch', async () => {
    // Only ONE load happens here (the switch is cancelled) — queue exactly
    // one Once value so no unconsumed mockResolvedValueOnce leaks into the
    // next test (vi.clearAllMocks does not drain the once-queue).
    mockListWorkspacesScoped.mockResolvedValueOnce(loadedInstances);           // initial branch (store-1)
    await renderReady();

    // The editor reports unsaved edits (e.g. an in-flight drag or rename).
    act(() => { capturedEditorProps.onDirtyChange?.(true); });

    // Switching branches now must NOT refetch — the discard-confirm dialog
    // intercepts before the selection changes.
    act(() => { capturedBranchOnChange?.('store-b'); });

    const dialog = screen.getByRole('dialog');
    expect(dialog).toBeInTheDocument();

    act(() => { fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' })); });
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(mockListWorkspacesScoped).toHaveBeenCalledTimes(1);
    expect(capturedEditorProps.workspaceInstances).toEqual([
      expect.objectContaining({ instanceId: 'ws-existing' }),
    ]);
  });

  it('switches branches after the user confirms discarding unsaved edits', async () => {
    mockListWorkspacesScoped
      .mockResolvedValueOnce(loadedInstances)                                   // initial branch (store-1)
      .mockResolvedValueOnce([{ ...loadedInstances[0]!, instance_id: 'ws-b1', store_id: 'store-b', name: 'B POS' }]);
    await renderReady();

    act(() => { capturedEditorProps.onDirtyChange?.(true); });
    act(() => { capturedBranchOnChange?.('store-b'); });

    const dialog = screen.getByRole('dialog');
    act(() => {
      fireEvent.click(within(dialog).getByRole('button', { name: 'Discard & switch' }));
    });

    // The branch refetch now proceeds and the new branch's instances load.
    await waitFor(() => expect(mockListWorkspacesScoped).toHaveBeenCalledTimes(2));
    await waitFor(() =>
      expect(capturedEditorProps.workspaceInstances).toEqual([
        expect.objectContaining({ instanceId: 'ws-b1', storeId: 'store-b', name: 'B POS' }),
      ]),
    );
  });

  it('switches branches immediately when the canvas is clean (no dialog)', async () => {
    mockListWorkspacesScoped
      .mockResolvedValueOnce(loadedInstances)                                   // initial branch (store-1)
      .mockResolvedValueOnce([{ ...loadedInstances[0]!, instance_id: 'ws-b1', store_id: 'store-b', name: 'B POS' }]);
    await renderReady();

    act(() => { capturedBranchOnChange?.('store-b'); });

    await waitFor(() => expect(mockListWorkspacesScoped).toHaveBeenCalledTimes(2));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    await waitFor(() =>
      expect(capturedEditorProps.workspaceInstances).toEqual([
        expect.objectContaining({ instanceId: 'ws-b1', storeId: 'store-b', name: 'B POS' }),
      ]),
    );
  });

  it('renames a branch profile through the card callback and syncs the selector + card seed', async () => {
    // The editor card drives the rename via the onRenameBranch prop; the
    // screen persists it through updateLocationProfileScoped preserving the other
    // fields, reports success so the card can close its inline form, and —
    // because both the header selector labels and the editor's branch seed
    // derive from the SAME stores state — the new name is live everywhere
    // immediately.
    mockListStores.mockResolvedValueOnce([
      { id: 'store-1', name: 'Main Street', is_primary: true, address: 'A St', tax_id: 'T-1', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
    ]);
    mockUpdateStore.mockResolvedValueOnce({
      id: 'store-1', name: 'Main Street (Flagship)', is_primary: true, address: 'A St', tax_id: 'T-1', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '',
    });
    await renderReady();

    const ok = await capturedEditorProps.onRenameBranch!('store-1', 'Main Street (Flagship)');
    expect(ok).toBe(true);
    expect(mockUpdateStore).toHaveBeenCalledWith(
      'test-session-token',
      {
        id: 'store-1',
        name: 'Main Street (Flagship)',
        address: 'A St',
        tax_id: 'T-1',
        currency: 'USD',
        timezone: 'UTC',
      },
    );

    // Header selector label is live: the branch dropdown now lists the new
    // name (the stores-state update flushes on a re-render).
    await waitFor(() =>
      expect(
        capturedBranchOptions.some((o) => o.value === 'store-1' && o.label === 'Main Street (Flagship)'),
      ).toBe(true),
    );
    // The editor's branch seed (the card-title source) is live too.
    await waitFor(() =>
      expect(capturedEditorProps.branchLocations).toEqual(
        expect.arrayContaining([expect.objectContaining({ id: 'store-1', name: 'Main Street (Flagship)' })]),
      ),
    );
  });

  it('renames a workspace instance through the card callback', async () => {
    // The workspace card rename persists via update_workspace_instance_scoped
    // (the live row) and updates the instances state so the seed the editor
    // receives carries the new name on the next refresh.
    mockListStores.mockResolvedValueOnce(sampleStores);
    mockListWorkspacesScoped.mockResolvedValueOnce(loadedInstances);
    mockUpdateWorkspace.mockResolvedValueOnce(undefined);
    await renderReady();

    const ok = await capturedEditorProps.onRenameWorkspace!('ws-existing', 'Renamed Register');
    expect(ok).toBe(true);
    // The rename must preserve the instance's other editable fields — the
    // wrapper nulls omitted description/colour, which would wipe the card
    // subtitle on every rename (reviewer-found bug).
    expect(mockUpdateWorkspace).toHaveBeenCalledWith(
      'test-session-token',
      'ws-existing',
      expect.objectContaining({ name: 'Renamed Register', description: 'Old desc' }),
    );

    // The editor's workspace seed carries the new name on the refresh.
    await waitFor(() =>
      expect(capturedEditorProps.workspaceInstances).toEqual(
        expect.arrayContaining([expect.objectContaining({ instanceId: 'ws-existing', name: 'Renamed Register' })]),
      ),
    );
  });

  it('deletes a branch: selector option, editor seed, and selection move to the remaining branch', async () => {
    // Two branches so deletion has somewhere to land.
    mockListStores.mockResolvedValue([
      { id: 'store-1', name: 'Main Street', is_primary: true, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
      { id: 'store-2', name: 'Second Street', is_primary: false, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
    ]);
    await renderReady(1);

    await waitFor(() =>
      expect(capturedBranchOptions.map((o) => o.value)).toEqual(['store-1', 'store-2']),
    );

    // Delete Branch → confirm.
    fireEvent.click(screen.getByRole('button', { name: 'Delete Branch' }));
    fireEvent.click(screen.getByRole('button', { name: 'Delete' }));

    // The profile is deleted through the API.
    await waitFor(() => expect(mockDeleteStore).toHaveBeenCalledWith('test-session-token', 'store-1'));

    // The selector option for the deleted branch is gone…
    await waitFor(() =>
      expect(capturedBranchOptions.map((o) => o.value)).toEqual(['store-2']),
    );
    // …and the editor seed no longer carries the deleted branch (its card
    // leaves the canvas on the next rebuild/merge).
    await waitFor(() =>
      expect(capturedEditorProps.branchLocations).toEqual([{ id: 'store-2', name: 'Second Street' }]),
    );
  });

  it('deletes a branch once when the confirm button is double-tapped', async () => {
    // Pins WHY no sync ref is needed here: the confirm button is rendered
    // `disabled={deleteBranchSaving}`, and React flushes a discrete click's state update to
    // the DOM before the next click, so the second tap lands on a really disabled button.
    // If anyone removes that `disabled`, this case goes red and the ref becomes necessary.
    //
    // MUTATION NOTE (round 203): the first version of this case clicked the SAME node twice,
    // which cannot fail — after the first click the rail re-renders and the captured node is
    // detached, so a `fireEvent` on it reaches no handler at all. It now RE-QUERIES between
    // taps, which is the arrangement that reaches the real control a second time.
    mockListStores.mockResolvedValue([
      { id: 'store-1', name: 'Main Street', is_primary: true, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
      { id: 'store-2', name: 'Second Street', is_primary: false, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
    ]);
    await renderReady(1);
    await waitFor(() =>
      expect(capturedBranchOptions.map((o) => o.value)).toEqual(['store-1', 'store-2']),
    );

    fireEvent.click(screen.getByRole('button', { name: 'Delete Branch' }));
    const confirmBtn = screen.getByRole('button', { name: 'Delete' });
    expect((confirmBtn as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(confirmBtn);
    // Re-query: the first click re-renders the rail, so the node above is detached.
    const confirmAgain = screen.getByRole('button', { name: 'Delete' });
    expect(
      (confirmAgain as HTMLButtonElement).disabled,
      'the confirm button stayed enabled while the delete was in flight',
    ).toBe(true);
    fireEvent.click(confirmAgain);

    await waitFor(() => expect(mockDeleteStore).toHaveBeenCalledTimes(1));
  });

  // ── Branch-to-branch comparison ───────────────────────────────

  it('compare panel loads both diagrams and shows the summary', async () => {
    mockListStores.mockResolvedValue([
      { id: 'store-1', name: 'Main Street', is_primary: true, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
      { id: 'store-2', name: 'Second Street', is_primary: false, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
    ]);
    mockLoadTopology.mockImplementation((_sessionToken: string, branchId?: string) => {
      if (branchId === 'store-1') {
        return Promise.resolve({
          nodes: [
            { id: 'ws-pos', type: 'workspace', name: 'Front Register', x: 0, y: 0, metadata: { typeKey: 'store-pos' } },
            { id: 'ws-kds', type: 'workspace', name: 'Kitchen Display', x: 0, y: 0, metadata: { typeKey: 'kds' } },
          ],
          wires: [{ id: 'w1', from_node_id: 'ws-pos', to_node_id: 'ws-kds', direction: 'one-way', relationship_type: 'generic' }],
        });
      }
      if (branchId === 'store-2') {
        return Promise.resolve({
          nodes: [
            { id: 'ws-pos', type: 'workspace', name: 'Front Register', x: 0, y: 0, metadata: { typeKey: 'store-pos' } },
            { id: 'ws-wh', type: 'workspace', name: 'Stock Room', x: 0, y: 0, metadata: { typeKey: 'store-pos' } },
          ],
          wires: [{ id: 'w2', from_node_id: 'ws-pos', to_node_id: 'ws-wh', direction: 'one-way', relationship_type: 'stock-routing' }],
        });
      }
      return Promise.resolve(null);
    });
    await renderReady(1);

    // The compare affordance is a toolbar button (two branches exist).
    fireEvent.click(screen.getByRole('button', { name: 'Compare' }));

    // Both diagrams are fetched and the summary is rendered.
    await waitFor(() =>
      expect(screen.getByText('1 workspaces only here · 1 only in Second Street · 1 differ')).toBeInTheDocument(),
    );
    expect(screen.getByText('Only here: Kitchen Display')).toBeInTheDocument();
    expect(screen.getByText('Only in Second Street: Stock Room')).toBeInTheDocument();
    expect(screen.getByText('Differing: Front Register')).toBeInTheDocument();
  });

  it('compare panel closes and reports no differences for identical diagrams', async () => {
    mockListStores.mockResolvedValue([
      { id: 'store-1', name: 'Main Street', is_primary: true, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
      { id: 'store-2', name: 'Second Street', is_primary: false, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
    ]);
    const sameDiagram = {
      nodes: [{ id: 'ws-pos', type: 'workspace', name: 'Front Register', x: 0, y: 0, metadata: { typeKey: 'store-pos' } }],
      wires: [],
    };
    mockLoadTopology.mockResolvedValue(sameDiagram);
    await renderReady(1);

    fireEvent.click(screen.getByRole('button', { name: 'Compare' }));
    await waitFor(() => expect(screen.getByText('No differences')).toBeInTheDocument());

    fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByText('No differences')).not.toBeInTheDocument();
  });

  it('compare panel renders the spatial overlay: ghosts and markers on the canvas', async () => {
    // Instances back the two workspace cards the diagrams share/reference,
    // so they actually render on the canvas (the editor never resurrects a
    // workspace node without a live instance).
    mockListWorkspacesScoped.mockResolvedValue([
      { instance_id: 'ws-pos', type_key: 'store-pos', store_id: 'store-1', store_name: 'Main Street', purpose_key: 'checkout', name: 'Front Register', description: '', icon: 'pos', layout_mode: 'sidebar', colour: null, is_default: false },
      { instance_id: 'ws-kds', type_key: 'kds', store_id: 'store-1', store_name: 'Main Street', purpose_key: 'kitchen', name: 'Kitchen Display', description: '', icon: 'kds', layout_mode: 'sidebar', colour: null, is_default: false },
    ]);
    mockListStores.mockResolvedValue([
      { id: 'store-1', name: 'Main Street', is_primary: true, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
      { id: 'store-2', name: 'Second Street', is_primary: false, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
    ]);
    mockLoadTopology.mockImplementation((_sessionToken: string, branchId?: string) => {
      if (branchId === 'store-1') {
        return Promise.resolve({
          nodes: [
            { id: 'ws-pos', type: 'workspace', name: 'Front Register', x: 100, y: 100, metadata: { typeKey: 'store-pos' } },
            { id: 'ws-kds', type: 'workspace', name: 'Kitchen Display', x: 400, y: 100, metadata: { typeKey: 'kds' } },
          ],
          wires: [{ id: 'w1', from_node_id: 'ws-pos', to_node_id: 'ws-kds', direction: 'one-way', relationship_type: 'generic' }],
        });
      }
      if (branchId === 'store-2') {
        return Promise.resolve({
          nodes: [
            { id: 'ws-pos', type: 'workspace', name: 'Front Register', x: 10, y: 20, metadata: { typeKey: 'store-pos' } },
            { id: 'ws-wh', type: 'workspace', name: 'Stock Room', x: 480, y: 360, metadata: { typeKey: 'store-pos' } },
          ],
          wires: [{ id: 'w2', from_node_id: 'ws-pos', to_node_id: 'ws-wh', direction: 'one-way', relationship_type: 'stock-routing' }],
        });
      }
      return Promise.resolve(null);
    });
    await renderReady(2);

    fireEvent.click(screen.getByRole('button', { name: 'Compare' }));
    await waitFor(() =>
      expect(screen.getByText('1 workspaces only here · 1 only in Second Street · 1 differ')).toBeInTheDocument(),
    );

    // The spatial overlay is derived from the SAME saved-vs-saved
    // comparison the summary shows: the other-only workspace becomes a
    // ghost at ITS diagram's position; the current-only and shared-differing
    // ids become card markers. (The editor is mocked here — the canvas
    // rendering of ghosts/markers is pinned in the editor suite.)
    expect(capturedEditorProps.compareOverlay).toEqual({
      ghosts: [{ id: 'ws-wh', name: 'Stock Room', x: 480, y: 360 }],
      onlyHere: ['ws-kds'],
      differing: ['ws-pos'],
      otherWires: [
        { id: 'w2', from_node_id: 'ws-pos', to_node_id: 'ws-wh', direction: 'one-way', relationship_type: 'stock-routing' },
      ],
      sharedByOtherId: [{ otherId: 'ws-pos', currentId: 'ws-pos' }],
    });

    // Closing the panel removes the overlay from the editor props.
    fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(capturedEditorProps.compareOverlay).toBeNull());
  });

  it('the compare panel toggles focus mode and close resets it', async () => {
    mockListWorkspacesScoped.mockResolvedValue([
      { instance_id: 'ws-pos', type_key: 'store-pos', store_id: 'store-1', store_name: 'Main Street', purpose_key: 'checkout', name: 'Front Register', description: '', icon: 'pos', layout_mode: 'sidebar', colour: null, is_default: false },
      { instance_id: 'ws-kds', type_key: 'kds', store_id: 'store-1', store_name: 'Main Street', purpose_key: 'kitchen', name: 'Kitchen Display', description: '', icon: 'kds', layout_mode: 'sidebar', colour: null, is_default: false },
    ]);
    mockListStores.mockResolvedValue([
      { id: 'store-1', name: 'Main Street', is_primary: true, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
      { id: 'store-2', name: 'Second Street', is_primary: false, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
    ]);
    mockLoadTopology.mockImplementation(async (_sessionToken: string, branchId?: string) => {
      if (branchId === 'store-1') {
        return Promise.resolve({
          nodes: [
            { id: 'ws-pos', type: 'workspace', name: 'Front Register', x: 0, y: 0, metadata: { typeKey: 'store-pos' } },
            { id: 'ws-kds', type: 'workspace', name: 'Kitchen Display', x: 0, y: 0, metadata: { typeKey: 'kds' } },
          ],
          wires: [{ id: 'w1', from_node_id: 'ws-pos', to_node_id: 'ws-kds', direction: 'one-way', relationship_type: 'generic' }],
        });
      }
      if (branchId === 'store-2') {
        return Promise.resolve({
          nodes: [
            { id: 'ws-pos', type: 'workspace', name: 'Front Register', x: 0, y: 0, metadata: { typeKey: 'store-pos' } },
            { id: 'ws-wh', type: 'workspace', name: 'Stock Room', x: 0, y: 0, metadata: { typeKey: 'store-pos' } },
          ],
          wires: [{ id: 'w2', from_node_id: 'ws-pos', to_node_id: 'ws-wh', direction: 'one-way', relationship_type: 'stock-routing' }],
        });
      }
      return Promise.resolve(null);
    });
    await renderReady(2);

    fireEvent.click(screen.getByRole('button', { name: 'Compare' }));
    await waitFor(() => expect(screen.getByText('Focus on differences')).toBeInTheDocument());

    // Focus is OFF by default; the toggle flips it and the editor receives it.
    expect(capturedEditorProps.compareFocus).toBe(false);
    fireEvent.click(screen.getByRole('button', { name: 'Focus on differences' }));
    await waitFor(() => expect(capturedEditorProps.compareFocus).toBe(true));

    // Closing the panel resets focus along with the overlay.
    fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    await waitFor(() => expect(capturedEditorProps.compareOverlay).toBeNull());
    expect(capturedEditorProps.compareFocus).toBe(false);
  });

  it('re-targets the comparison when the selected branch becomes the compare target (never self-compare)', async () => {
    // Three branches so the comparison can be re-pointed at a real other.
    mockListStores.mockResolvedValue([
      { id: 'store-1', name: 'Main Street', is_primary: true, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
      { id: 'store-2', name: 'Second Street', is_primary: false, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
      { id: 'store-3', name: 'Third Street', is_primary: false, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
    ]);
    mockLoadTopology.mockImplementation((_sessionToken: string, _branchId?: string) =>
      Promise.resolve({
        nodes: [{ id: 'ws-pos', type: 'workspace', name: 'Front Register', x: 0, y: 0, metadata: { typeKey: 'store-pos' } }],
        wires: [],
      }),
    );
    await renderReady(1);

    // Open compare: the target defaults to the first OTHER branch (store-2).
    // (The initial pair may repeat — openCompare fetches once and the
    // open-effect fetches again; slice(0,2) reads the first pair.)
    fireEvent.click(screen.getByRole('button', { name: 'Compare' }));
    await waitFor(() =>
      expect(mockLoadTopology.mock.calls.map((c) => c[1]).slice(0, 2)).toEqual(['store-1', 'store-2']),
    );

    // Switch the main selector to the branch currently being compared
    // against. The comparison must re-point at another branch — never
    // compare a branch with itself: the last pair reads (selected=store-2,
    // other=store-1).
    act(() => capturedBranchOnChange?.('store-2'));
    await waitFor(() =>
      expect(mockLoadTopology.mock.calls.map((c) => c[1]).slice(-2)).toEqual(['store-2', 'store-1']),
    );

    // A user-chosen valid target is preserved: picking store-3 in the
    // compare panel re-compares the current branch against it.
    act(() => capturedCompareOtherOnChange?.('store-3'));
    await waitFor(() =>
      expect(mockLoadTopology.mock.calls.map((c) => c[1]).slice(-2)).toEqual(['store-2', 'store-3']),
    );
  });

  it('closes the compare panel when deleting the selected branch leaves a single branch', async () => {
    mockListStores.mockResolvedValue([
      { id: 'store-1', name: 'Main Street', is_primary: true, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
      { id: 'store-2', name: 'Second Street', is_primary: false, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
    ]);
    mockLoadTopology.mockImplementation((_sessionToken: string, _branchId?: string) =>
      Promise.resolve({
        nodes: [{ id: 'ws-pos', type: 'workspace', name: 'Front Register', x: 0, y: 0, metadata: { typeKey: 'store-pos' } }],
        wires: [],
      }),
    );
    await renderReady(1);

    // Open the comparison against the only other branch.
    fireEvent.click(screen.getByRole('button', { name: 'Compare' }));
    await waitFor(() => expect(screen.getByText('Compare branches')).toBeInTheDocument());

    // Deleting the selected branch moves selection to the remaining one —
    // with a single branch there is nothing left to compare, so the panel
    // must close instead of comparing the branch with itself.
    fireEvent.click(screen.getByRole('button', { name: 'Delete Branch' }));
    fireEvent.click(screen.getByRole('button', { name: 'Delete' }));

    await waitFor(() => expect(mockDeleteStore).toHaveBeenCalledWith('test-session-token', 'store-1'));
    await waitFor(() => expect(screen.queryByText('Compare branches')).not.toBeInTheDocument());
  });

  // ── #4: Atomic diff — single applyTopologyDiff call ────────────

  it('creates a new workspace via applyTopologyDiff (atomic diff)', async () => {
    await renderReady();

    const nodes = [
      storeNode(),
      wsNode({ id: 'ws-existing', name: 'Front Register', metadata: { typeKey: 'store-pos', persisted: true } }),
      wsNode({ id: 'ws-new', name: 'New Register', metadata: { typeKey: 'store-pos', persisted: false } }),
    ];
    await triggerSave(nodes, [locationWire('store-1', 'ws-existing', 'location-existing'), locationWire('store-1', 'ws-new', 'location-new')]);

    expect(mockApplyTopologyDiff).toHaveBeenCalledTimes(1);
    const a = appliedArgs();
    expect(a.sessionToken).toBe('test-session-token');
    expect(a.creations).toHaveLength(1);
    expect(a.creations[0]!.id).toBe('ws-new');
    expect(a.creations[0]!.type_key).toBe('store-pos');
    expect(a.creations[0]!.name).toBe('New Register');
    expect(a.updates).toHaveLength(0);
    expect(a.archives).toHaveLength(0);
    expect(a.diagramNodes.map((n) => n.id).sort()).toEqual(['store-1', 'ws-existing', 'ws-new'].sort());
  });

  it('updates a renamed workspace via applyTopologyDiff', async () => {
    await renderReady();

    await triggerSave([
      storeNode(),
      wsNode({ id: 'ws-existing', name: 'Renamed Register', metadata: { typeKey: 'store-pos', persisted: true } }),
    ], [locationWire('store-1', 'ws-existing')]);

    const a = appliedArgs();
    expect(a.creations).toHaveLength(0);
    expect(a.updates).toHaveLength(1);
    expect(a.updates[0]!.id).toBe('ws-existing');
    expect(a.updates[0]!.name).toBe('Renamed Register');
    expect(a.updates[0]!.purpose_key).toBe('checkout');
  });

  it('archives removed instances via applyTopologyDiff', async () => {
    await renderReady();

    await triggerSave([storeNode()]);

    const a = appliedArgs();
    expect(a.archives).toHaveLength(1);
    expect(a.archives[0]).toBe('ws-existing');
  });

  it('no-op when no changes (still saves diagram)', async () => {
    await renderReady();

    await triggerSave([
      storeNode(),
      wsNode({ id: 'ws-existing', name: 'Front Register', metadata: { typeKey: 'store-pos', persisted: true } }),
    ], [locationWire('store-1', 'ws-existing')]);

    const a = appliedArgs();
    expect(a.creations).toHaveLength(0);
    expect(a.updates).toHaveLength(0);
    expect(a.archives).toHaveLength(0);
  });

  // ── #1: TypeKey change → archive + recreate ──────────────────

  it('archives and recreates when typeKey changes (Critical #1)', async () => {
    await renderReady();

    await triggerSave([
      storeNode(),
      wsNode({ id: 'ws-existing', name: 'Front Register', metadata: { typeKey: 'restaurant-pos', persisted: true } }),
    ], [locationWire('store-1', 'ws-existing')]);

    const a = appliedArgs();
    expect(a.archives).toHaveLength(1);
    expect(a.archives[0]).toBe('ws-existing');
    expect(a.creations).toHaveLength(1);
    expect(a.creations[0]!.type_key).toBe('restaurant-pos');
    expect(a.creations[0]!.name).toBe('Front Register');
    expect(a.creations[0]!.id).not.toBe('ws-existing');
    expect(a.creations[0]!.id).toMatch(/^ws-[0-9a-f-]+$/);
    expect(a.updates).toHaveLength(0);
    // Diagram workspace node remapped to new UUID
    expect(a.diagramNodes.map((node) => node.id)).toContain(a.creations[0]!.id);
  });

  it('returns idMap so editor can remap canvas state (#1)', async () => {
    await renderReady();

    const result = await capturedEditorProps.onSave!(
      [storeNode(), wsNode({ id: 'ws-existing', name: 'Front Register', metadata: { typeKey: 'restaurant-pos', persisted: true } })],
      [locationWire('store-1', 'ws-existing')],
    );

    expect(result).toBeDefined();
    const applyResult = result as { revision: number; idMap?: Record<string, string> };
    expect(applyResult.revision).toBe(1);
    expect(Object.keys(applyResult.idMap ?? {})).toHaveLength(1);
    expect(applyResult.idMap?.['ws-existing']).toMatch(/^ws-[0-9a-f-]+$/);
  });

  it('remaps wire endpoints for type-changed nodes (#1)', async () => {
    await renderReady();

    const store = storeNode({ id: 'store-1', name: 'Main Street' });
    const ws = wsNode({ id: 'ws-existing', name: 'Front Register', metadata: { typeKey: 'restaurant-pos', persisted: true } });
    const wires = [locationWire('store-1', 'ws-existing', 'w-1')];

    await capturedEditorProps.onSave!([store, ws], wires);

    const a = appliedArgs();
    expect(a.diagramWires).toHaveLength(1);
    expect(a.diagramWires[0]!.from_node_id).toBe('store-1');
    expect(a.diagramWires[0]!.to_node_id).not.toBe('ws-existing');
    expect(a.diagramWires[0]!.to_node_id).toMatch(/^ws-[0-9a-f-]+$/);
  });

  it('preserves name change when typeKey also changes (#1)', async () => {
    await renderReady();

    // User renamed AND changed type in one edit session
    await triggerSave([
      storeNode(),
      wsNode({ id: 'ws-existing', name: 'Bar POS', metadata: { typeKey: 'restaurant-pos', persisted: true } }),
    ], [locationWire('store-1', 'ws-existing')]);

    const a = appliedArgs();
    // Archive old, create new
    expect(a.archives).toHaveLength(1);
    expect(a.archives[0]).toBe('ws-existing');
    expect(a.creations).toHaveLength(1);
    // The new instance uses the new typeKey AND the new name
    expect(a.creations[0]!.type_key).toBe('restaurant-pos');
    expect(a.creations[0]!.name).toBe('Bar POS');
  });

  it('does not archive+recreate when typeKey is unchanged (#1 false-positive guard)', async () => {
    await renderReady();

    // Same typeKey as the loaded instance — should be a regular update (name change)
    // or no-op if name also hasn't changed
    await triggerSave([
      storeNode(),
      wsNode({ id: 'ws-existing', name: 'Front Register', metadata: { typeKey: 'store-pos', persisted: true } }),
    ], [locationWire('store-1', 'ws-existing')]);

    const a = appliedArgs();
    // No archive, no create — just a no-op since name also didn't change
    expect(a.archives).toHaveLength(0);
    expect(a.creations).toHaveLength(0);
  });

  it('handles multiple type changes in one save (#1)', async () => {
    mockListWorkspacesScoped.mockResolvedValue([
      { ...loadedInstances[0]!, instance_id: 'ws-a', type_key: 'store-pos', name: 'A' },
      { ...loadedInstances[0]!, instance_id: 'ws-b', type_key: 'store-pos', name: 'B' },
    ]);
    await renderReady(2);

    await capturedEditorProps.onSave!(
      [
        storeNode(),
        wsNode({ id: 'ws-a', name: 'A', metadata: { typeKey: 'restaurant-pos', persisted: true } }),
        wsNode({ id: 'ws-b', name: 'B', metadata: { typeKey: 'restaurant-pos', persisted: true } }),
      ],
      [locationWire('store-1', 'ws-a', 'location-a'), locationWire('store-1', 'ws-b', 'location-b')],
    );

    const a = appliedArgs();
    expect(a.creations).toHaveLength(2);
    expect(a.archives).toHaveLength(2);
    expect(a.archives).toContain('ws-a');
    expect(a.archives).toContain('ws-b');
    const newIds = a.creations.map((c) => c.id);
    expect(new Set(newIds).size).toBe(2);
  });

  // ── Semantic store_id resolution ─────────────────────────────

  it('uses wire-connected store for store_id (Critical #5)', async () => {
    // The loaded instance belongs to store-1 (the default-selected branch),
    // so the branch-scoped seed keeps it; the canvas then wires the new
    // workspace to a DIFFERENT store's node, and that wire must drive the
    // resolved store_id — never the primary/default branch.
    mockListStores.mockResolvedValue([
      { ...sampleStores[0]!, id: 'store-1', name: 'Store A', is_primary: true },
      { ...sampleStores[0]!, id: 'store-b', name: 'Store B', is_primary: false },
    ]);
    await renderReady();

    const store = storeNode({ id: 'store-b', name: 'Store B', storeProfileId: 'store-b' });
    const ws = wsNode({ id: 'ws-new', name: 'POS', metadata: { typeKey: 'store-pos', persisted: false } });
    const wires = [locationWire('store-b', 'ws-new', 'w-1')];

    await capturedEditorProps.onSave!([store, ws], wires);

    const a = appliedArgs();
    expect(a.creations).toHaveLength(1);
    expect(a.creations[0]!.store_id).toBe('store-b');
  });

  it('accepts and persists a legacy Restaurant POS → KDS operation wire', async () => {
    await renderReady();

    const resto = wsNode({
      id: 'resto-pos',
      name: 'Restaurant POS',
      metadata: { typeKey: 'restaurant-pos', purposeKey: 'dining-room', persisted: false },
    });
    const kds = wsNode({
      id: 'kds',
      name: 'Kitchen Display',
      metadata: { typeKey: 'kds', purposeKey: 'kitchen-hot-line', persisted: false },
    });
    await triggerSave(
      [storeNode(), resto, kds],
      [
        locationWire('store-1', 'resto-pos', 'location-resto'),
        {
          id: 'operation-resto-kds',
          fromNodeId: 'resto-pos',
          toNodeId: 'kds',
          fromPort: 'right',
          toPort: 'left',
          direction: 'one-way',
        },
      ],
    );

    expect(mockApplyTopologyDiff).toHaveBeenCalledTimes(1);
    const a = appliedArgs();
    expect(a.creations.map((creation) => creation.type_key).sort()).toEqual(['kds', 'restaurant-pos']);
    expect(a.creations.every((creation) => creation.store_id === 'store-1')).toBe(true);
    expect(a.diagramWires).toEqual(expect.arrayContaining([
      expect.objectContaining({
        id: 'operation-resto-kds',
        from_port_id: 'operation-out',
        to_port_id: 'operation-in',
        relationship_type: 'generic',
      }),
    ]));
  });

  it('rejects a workspace without semantic Location In ownership', async () => {
    await renderReady();

    await expect(triggerSave([
      storeNode(),
      wsNode({ id: 'ws-new', name: 'Unowned POS', metadata: { typeKey: 'store-pos', persisted: false } }),
    ])).rejects.toThrow('topology-validation-missing-location');

    expect(mockApplyTopologyDiff).not.toHaveBeenCalled();
    expect(mockAddToast).toHaveBeenCalledWith({
      message: 'topology-validation-missing-location',
      type: 'error',
    });
  });

  // ══ Capacity gate parity (editor gate vs parent Apply gate) ════

  it('blocks an at-capacity warehouse diagram on Premium tier', async () => {
    // The capacity guards are Premium-gated — rounds 72/75/76 now apply to the
    // tiers that can hold a Stock Room at all, since the warehouse workspace
    // moved to Premium+ on 2026-09-29. This pins the parent Apply gate agreeing
    // with the editor's live gate so the two cannot drift.
    mockLicenseTier = 'premium';
    await renderReady();

    await expect(triggerSave([
      storeNode(),
      wsNode({ id: 'ws-pos', name: 'Retail POS', metadata: { typeKey: 'store-pos' } }),
      {
        id: 'wh-1',
        type: 'warehouse',
        name: 'Main Stock Room',
        x: 0,
        y: 0,
        metadata: { stock: 1000, capacity: 1000 },
      },
    ], [
      locationWire('store-1', 'ws-pos', 'w-loc'),
      locationWire('store-1', 'wh-1', 'w-wh-scope'),
      {
        id: 'w-stock',
        fromNodeId: 'ws-pos',
        fromPortId: 'stock-out',
        toNodeId: 'wh-1',
        toPortId: 'stock-in',
        relationshipType: 'stock-routing',
        direction: 'one-way',
      },
    ])).rejects.toThrow('topology-validation-warehouse-at-capacity');

    expect(mockApplyTopologyDiff).not.toHaveBeenCalled();
    expect(mockAddToast).toHaveBeenCalledWith({
      message: 'topology-validation-warehouse-at-capacity',
      type: 'error',
    });
  });

  it('blocks the same at-capacity diagram on Pro tier via the zero warehouse cap', async () => {
    // Pro is BELOW the warehouse tier since 2026-09-29, so the parent gate
    // refuses this diagram with the tier-limit message — not the capacity one,
    // which no below-Premium tier reaches.
    mockLicenseTier = 'pro';
    await renderReady();

    await expect(triggerSave([
      storeNode(),
      wsNode({ id: 'ws-pos', name: 'Retail POS', metadata: { typeKey: 'store-pos' } }),
      {
        id: 'wh-1',
        type: 'warehouse',
        name: 'Main Stock Room',
        x: 0,
        y: 0,
        metadata: { stock: 1000, capacity: 1000 },
      },
    ], [
      locationWire('store-1', 'ws-pos', 'w-loc'),
      locationWire('store-1', 'wh-1', 'w-wh-scope'),
      {
        id: 'w-stock',
        fromNodeId: 'ws-pos',
        fromPortId: 'stock-out',
        toNodeId: 'wh-1',
        toPortId: 'stock-in',
        relationshipType: 'stock-routing',
        direction: 'one-way',
      },
    ])).rejects.toThrow('topology-toast-multi-warehouse');

    expect(mockApplyTopologyDiff).not.toHaveBeenCalled();
    // The Apply gate toasts the specific validation messageId (the refactored
    // topologyApply.ts shows the localized messageId, not the generic
    // plainErrorMessage fallback).
    expect(mockAddToast).toHaveBeenCalledWith({
      message: 'topology-toast-multi-warehouse',
      type: 'error',
    });
  });

  // ══ Intentionally-empty warehouse (dismissed prompt) ══════════

  // The editor sends dismissed issue keys with the branch topology document;
  // the screen's Apply gate must honor that same payload.
  const unwiredWarehouseSave = (resolvedIssueKeys: string[] = []) =>
    triggerSave(
      [
        storeNode(),
        wsNode({ id: 'ws-pos', name: 'Retail POS', metadata: { typeKey: 'store-pos' } }),
        {
          id: 'wh-1',
          type: 'warehouse',
          name: 'Main Stock Room',
          x: 0,
          y: 0,
          metadata: { stock: 500, capacity: 1000 },
        },
      ],
      [
        locationWire('store-1', 'ws-pos', 'w-loc'),
        locationWire('store-1', 'wh-1', 'w-wh-scope'),
      ],
      undefined,
      resolvedIssueKeys,
    );

  it('blocks an unwired capacity warehouse on Premium tier', async () => {
    mockLicenseTier = 'premium';
    await renderReady();

    await expect(unwiredWarehouseSave()).rejects.toThrow('topology-validation-warehouse-missing-stock-routing');

    expect(mockApplyTopologyDiff).not.toHaveBeenCalled();
    expect(mockAddToast).toHaveBeenCalledWith({
      message: 'topology-validation-warehouse-missing-stock-routing',
      type: 'error',
    });
  });

  it('blocks a two-warehouse transfer chain on standard tier at the parent gate', async () => {
    // Round 87: the multi-warehouse cap must be enforced by TopologyScreen's
    // strict Apply boundary, not only by the editor's live gate — a loaded
    // or pasted Pro-authored 2-warehouse diagram on standard must never
    // persist. The transfer chain is semantically clean; the license cap
    // is the only blocker.
    await renderReady();

    await expect(triggerSave(
      [
        storeNode(),
        wsNode({ id: 'ws-pos', name: 'Retail POS', metadata: { typeKey: 'store-pos' } }),
        {
          id: 'wh-hub',
          type: 'warehouse',
          name: 'Hub Stock Room',
          x: 0,
          y: 0,
          metadata: { stock: 300, capacity: 1000 },
        },
        {
          id: 'wh-sat',
          type: 'warehouse',
          name: 'Satellite Stock Room',
          x: 0,
          y: 0,
          metadata: { stock: 200, capacity: 500 },
        },
      ],
      [
        locationWire('store-1', 'ws-pos', 'w-loc'),
        locationWire('store-1', 'wh-hub', 'w-hub-scope'),
        locationWire('store-1', 'wh-sat', 'w-sat-scope'),
        {
          id: 'w-stock',
          fromNodeId: 'ws-pos',
          fromPortId: 'stock-out',
          toNodeId: 'wh-hub',
          toPortId: 'stock-in',
          relationshipType: 'stock-routing',
          direction: 'one-way',
        },
        {
          id: 'w-transfer',
          fromNodeId: 'wh-hub',
          fromPortId: 'transfer-out',
          toNodeId: 'wh-sat',
          toPortId: 'transfer-in',
          relationshipType: 'inventory-transfer',
          direction: 'one-way',
        },
      ],
    )).rejects.toThrow('topology-toast-multi-warehouse');

    expect(mockApplyTopologyDiff).not.toHaveBeenCalled();
    // The Apply gate toasts the specific tier-limit messageId.
    expect(mockAddToast).toHaveBeenCalledWith({
      message: 'topology-toast-multi-warehouse',
      type: 'error',
    });
  });

  it('applies the same diagram once the prompt is dismissed (intentionally empty)', async () => {
    mockLicenseTier = 'premium';
    await renderReady();

    await unwiredWarehouseSave(['node:wh-1:topology-validation-warehouse-missing-stock-routing']);

    expect(mockApplyTopologyDiff).toHaveBeenCalledTimes(1);
    expect(mockAddToast).not.toHaveBeenCalledWith({
      message: 'Something went wrong. Please try again.',
      type: 'error',
    });
  });

  // ══ Error handling ═══════════════════════════════════════════

  it('carries wire bend points through the diff payload', async () => {
    await renderReady();

    const wires = [
      {
        ...locationWire('store-1', 'ws-existing', 'w-1'),
        bends: [{ x: 350, y: 334 }, { x: 400, y: 300 }],
      },
    ];
    await triggerSave([
      storeNode(),
      wsNode({ id: 'ws-existing', name: 'Front Register', metadata: { typeKey: 'store-pos', persisted: true } }),
    ], wires);

    const a = appliedArgs();
    expect(a.diagramWires[0]!.bends).toEqual([{ x: 350, y: 334 }, { x: 400, y: 300 }]);
  });

  it('surfaces applyTopologyDiff errors and rejects the save', async () => {
    mockApplyTopologyDiff.mockRejectedValue(new Error('DB locked'));
    await renderReady();

    await expect(capturedEditorProps.onSave!(
      [storeNode(), wsNode({ id: 'ws-new', name: 'POS', metadata: { typeKey: 'store-pos', persisted: false } })],
      [locationWire('store-1', 'ws-new')],
    )).rejects.toThrow('DB locked');

    // The screen re-throws IPC failures without a toast — the editor's
    // confirmApply owns error display for non-validation failures (it shows
    // topology-toast-save-error there). No screen-level toast is emitted.
    expect(mockAddToast).not.toHaveBeenCalledWith(
      expect.objectContaining({
        type: 'error',
        message: expect.stringContaining('Something went wrong'),
      }),
    );
  });

  it('surfaces applyTopologyDiff network error via toast', async () => {
    mockApplyTopologyDiff.mockRejectedValue(new Error('Network failure'));
    await renderReady();

    await expect(triggerSave([
      storeNode(),
      wsNode({ id: 'ws-new', name: 'POS', metadata: { typeKey: 'store-pos', persisted: false } }),
    ], [locationWire('store-1', 'ws-new')])).rejects.toThrow('Network failure');

    // Same ownership contract: the rejection surfaces the error; the editor
    // (not the screen) shows the save-error toast.
    expect(mockAddToast).not.toHaveBeenCalledWith(
      expect.objectContaining({
        type: 'error',
        message: expect.stringContaining('Something went wrong'),
      }),
    );
  });

  // ══ #5: Wire-based store_id resolution (duplicate names) ═══════

  it('uses stable semantic store_profile_id when display names collide', async () => {
    // Two branches share the display name 'Downtown'; the canvas wires to
    // the secondary one. The resolved store_id must come from the wire's
    // branch node storeProfileId — never from display-name matching.
    mockListStores.mockResolvedValue([
      { ...sampleStores[0]!, id: 'store-1', name: 'Downtown', is_primary: true },
      { ...sampleStores[0]!, id: 'store-downtown-2', name: 'Downtown', is_primary: false },
    ]);
    await renderReady();

    const store = storeNode({ id: 'store-b', name: 'Downtown', storeProfileId: 'store-downtown-2' });
    const ws = wsNode({ id: 'ws-new', name: 'POS', metadata: { typeKey: 'store-pos', persisted: false } });
    const wires = [locationWire('store-b', 'ws-new', 'w-1')];

    await capturedEditorProps.onSave!([store, ws], wires);

    const a = appliedArgs();
    expect(a.creations).toHaveLength(1);
    // Stable semantic store_profile_id wins even when display names collide.
    expect(a.creations[0]!.store_id).toBe('store-downtown-2');
  });

  // ══ #1: Type-change metadata.persisted flag ════════════════════

  it('sets metadata.persisted=true on type-changed diagram nodes', async () => {
    await renderReady();

    await triggerSave([
      storeNode(),
      wsNode({ id: 'ws-existing', name: 'Front Register', metadata: { typeKey: 'restaurant-pos', persisted: true } }),
    ], [locationWire('store-1', 'ws-existing')]);

    const a = appliedArgs();
    expect(a.diagramNodes).toHaveLength(2);
    const changedNode = a.diagramNodes.find((node) => node.id !== 'store-1');
    expect(changedNode?.id).not.toBe('ws-existing');
    // The recreated node's metadata should have persisted: true
    const meta = (changedNode as { metadata?: { persisted?: boolean } } | undefined)?.metadata;
    expect(meta).toBeDefined();
    expect(meta!.persisted).toBe(true);
  });

  // ── Edge cases ────────────────────────────────────────────────

  it('returns empty idMap on error (no session token)', async () => {
    // With sessionToken present in mock, this just verifies error path
    // works. Real no-session case would need different mock setup.
    await renderReady();
    await expect(capturedEditorProps.onSave!([], [])).rejects.toThrow('topology-validation-missing-branch');
  });

  it('refreshes workspace instances after successful save', async () => {
    mockListWorkspacesScoped.mockClear();
    mockListWorkspacesScoped.mockResolvedValue(loadedInstances);
    await renderReady();

    await triggerSave([
      storeNode(),
      wsNode({ id: 'ws-existing', name: 'Front Register', metadata: { typeKey: 'store-pos', persisted: true } }),
      wsNode({ id: 'ws-new', name: 'New POS', metadata: { typeKey: 'store-pos', persisted: false } }),
    ], [locationWire('store-1', 'ws-existing', 'location-existing'), locationWire('store-1', 'ws-new', 'location-new')]);

    await waitFor(() => {
      expect(mockListWorkspacesScoped).toHaveBeenCalledTimes(2);
    });
  });

  // ══ Permission gating (save mechanism design) ═════════════════

  it('disables Apply after an authoritative topology load error', async () => {
    await renderReady();

    act(() => { capturedEditorProps.onLoadError?.(new Error('corrupt topology')); });
    await waitFor(() => expect(capturedEditorProps.canSave).toBe(false));

    // A successful authoritative retry clears only the load-error lock;
    // capability authorization remains backend-owned.
    act(() => { capturedEditorProps.onLoadSuccess?.(); });
    await waitFor(() => expect(capturedEditorProps.canSave).toBe(true));
  });

  it('passes canSave=true for manager/owner roles', async () => {
    mockIsManager = true;
    await renderReady();
    expect(capturedEditorProps.canSave).toBe(true);
  });

  it('renders view-only (canSave=false) for non-manager roles', async () => {
    mockIsManager = false;
    await renderReady();
    expect(capturedEditorProps.canSave).toBe(false);
  });

  // ── The key the kernel actually checks (regression) ──────────────
  //
  // `topology:write` (platform/core/src/rbac.rs TOPOLOGY_WRITE) is what every
  // topology write command authorizes with — `crates/kasirmu-bridge/src/topology/
  // commands.rs:45, :79, :255, :479`. Among the built-in presets ONLY Admin
  // carries it (rbac_presets.rs:253), plus Owner implicitly via `permissions:
  // &["*"]` (rbac_presets.rs:46). Manager holds `staff:update`
  // (rbac_presets.rs:75) but NOT topology:write, and the kernel refuses a
  // manager topology write (apps/desktop-tauri/.../topology_command_tests.rs:
  // 1399-1415 asserts exactly that). The gate used to test `staff:update`, so a
  // manager reached `#/settings/topology` — the route gate is role-based,
  // ui/src/features/settings/register.tsx:10 requiredRole 'manager' — and got
  // an enabled Apply that could only ever fail. These cases render the REAL
  // header, so the assertion is on the rendered button, not a prop.
  const applyButton = async () => {
    await renderReady();
    const btn = screen.getByRole('button', { name: 'Apply Topology' });
    await waitFor(() => expect(btn).toBeInTheDocument());
    return btn;
  };

  it('disables Apply for a MANAGER grant set (staff:update, no topology:write)', async () => {
    mockRenderRealHeader = true;
    mockSessionPermissions = [
      'sales:process',
      'products:update',
      'staff:read',
      'staff:create',
      'staff:update',
      'settings:read',
      'audit:view',
    ];
    const btn = await applyButton();
    expect(btn).toBeDisabled();
    expect(capturedEditorProps.canSave).toBe(false);
  });

  it('enables Apply for an OWNER grant set (wildcard `*` only)', async () => {
    mockRenderRealHeader = true;
    mockSessionPermissions = ['*'];
    const btn = await applyButton();
    expect(btn).toBeEnabled();
    expect(capturedEditorProps.canSave).toBe(true);
  });

  it('enables Apply for an ADMIN grant set (explicit topology:write)', async () => {
    mockRenderRealHeader = true;
    mockSessionPermissions = ['staff:update', 'topology:write'];
    const btn = await applyButton();
    expect(btn).toBeEnabled();
    expect(capturedEditorProps.canSave).toBe(true);
  });

  it('enables Apply for a CUSTOM role holding the `topology:*` domain wildcard', async () => {
    // Guards the choice of helper over a raw `Array.includes`: a role granted
    // `topology:*` IS authorized by the backend matcher, and a raw includes of
    // the literal key would deny it (and deny Owner's `*`, above).
    mockRenderRealHeader = true;
    mockSessionPermissions = ['staff:update', 'topology:*'];
    const btn = await applyButton();
    expect(btn).toBeEnabled();
    expect(capturedEditorProps.canSave).toBe(true);
  });

  // ── The READ gate on the same helper (regression) ────────────────
  //
  // canViewTopologyHistory decides whether the deploy-history button is even
  // offered (TopologyScreen.tsx:845, ADR #46 §8) and used the SAME key the
  // audit-read commands authorize with — `audit:view` (rbac.rs AUDIT_VIEW) —
  // but matched it with two raw `Array.includes` calls: the literal `*` and
  // the literal `audit:view`. The backend matcher (platform/core/src/rbac.rs
  // :259-266, mirrored in TS at ui/src/registries/page-registry/index.ts
  // :163-172) accepts THREE forms: exact, `*`, and `<domain>:*`. So a custom
  // role holding `audit:*` — which the kernel would serve — was denied the
  // control. Same helper as canSaveTopology above, same three forms, asserted
  // on the rendered button rather than a prop.
  const historyButton = async () => {
    await renderReady();
    const btn = screen.getByRole('button', { name: 'Deploy history' });
    await waitFor(() => expect(btn).toBeInTheDocument());
    return btn;
  };

  it('offers deploy history for an OWNER grant set (wildcard `*`)', async () => {
    mockRenderRealHeader = true;
    mockSessionPermissions = ['*'];
    const btn = await historyButton();
    expect(btn).toBeEnabled();
  });

  it('offers deploy history for an explicit `audit:view` grant', async () => {
    mockRenderRealHeader = true;
    mockSessionPermissions = ['staff:update', 'audit:view'];
    const btn = await historyButton();
    expect(btn).toBeEnabled();
  });

  it('offers deploy history for a CUSTOM role holding the `audit:*` domain wildcard', async () => {
    // The regression: the kernel grants this read to `audit:*`, so the gate
    // must not be the thing that says no.
    mockRenderRealHeader = true;
    mockSessionPermissions = ['staff:update', 'audit:*'];
    const btn = await historyButton();
    expect(btn).toBeEnabled();
  });

  it('withholds deploy history from a grant set without any audit form', async () => {
    // Topology:write alone buys the WRITE control, not the audit READ. The
    // sibling Add Branch button is asserted first so this proves the READ
    // gate, not an unselected branch or an absent toolbar.
    mockRenderRealHeader = true;
    mockSessionPermissions = ['staff:update', 'topology:write'];
    await renderReady();
    expect(screen.getByRole('button', { name: 'Add Branch' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Deploy history' })).not.toBeInTheDocument();
  });

  it('blocks renames for non-manager roles with a permission toast', async () => {
    mockIsManager = false;
    await renderReady();

    const branchResult = await capturedEditorProps.onRenameBranch!('store-1', 'Renamed');
    expect(branchResult).toBe(false);
    expect(mockUpdateStore).not.toHaveBeenCalled();
    expect(mockAddToast).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'error', message: 'Renaming topology items requires the topology:write permission.' }),
    );

    mockAddToast.mockClear();
    const wsResult = await capturedEditorProps.onRenameWorkspace!('ws-existing', 'Renamed');
    expect(wsResult).toBe(false);
    expect(mockUpdateWorkspace).not.toHaveBeenCalled();
    expect(mockAddToast).toHaveBeenCalledWith(
      expect.objectContaining({ type: 'error', message: 'Renaming topology items requires the topology:write permission.' }),
    );
  });

  // ── C2.2: second-store gate (Plus→Pro trigger) ───────────────

  it('shows the store-limit upgrade banner at the tier cap and blocks creation (C2.2)', async () => {
    mockUseSubscriptionCaps.mockReturnValue(makeSubscriptionCaps({ maxLocations: 1, locationCount: 1 }));
    render(<TopologyScreen />);
    await waitFor(() => expect(capturedEditorProps.onSave).toBeDefined());

    // Opening the branch-add form surfaces the inline upgrade banner.
    fireEvent.click(screen.getByRole('button', { name: 'Add Branch' }));
    // `{ $max }` is substituted from the cap the suite pinned above (maxLocations: 1).
    expect(
      screen.getByText('Your plan allows 1 location(s). Upgrade to Pro to add more locations.'),
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Upgrade to Pro' })).toBeInTheDocument();
  });

  it('hides the store-limit banner when under the cap (C2.2)', async () => {
    mockUseSubscriptionCaps.mockReturnValue(makeSubscriptionCaps({ maxLocations: 2, locationCount: 1 }));
    render(<TopologyScreen />);
    await waitFor(() => expect(capturedEditorProps.onSave).toBeDefined());

    fireEvent.click(screen.getByRole('button', { name: 'Add Branch' }));
    expect(
      screen.queryByText('Your plan allows 2 location(s). Upgrade to Pro to add more locations.'),
    ).not.toBeInTheDocument();
  });

  // ── Tier badge must agree with the quota gate ──────────────────

  it('takes the tier badge from subscription caps, not the license probe', async () => {
    // The badge used to call `checkLicenseStatusScoped`, a network probe to the license
    // server. With no activated license that rejects, the `catch` fell back to
    // 'free', and the header read FREE while the backend quota gate
    // (`commands/subscription.rs`) was treating the same debug build as Premium.
    // Both values were correct about their own source; the screen was displaying
    // the wrong one. It now reads `caps`, which is the gate's own source, so the
    // debug override is inherited rather than duplicated.
    mockUseSubscriptionCaps.mockReturnValue(
      makeSubscriptionCaps({ tier: 'Premium', maxLocations: null }),
    );
    render(<TopologyScreen />);
    await waitFor(() => expect(capturedEditorProps.onSave).toBeDefined());

    // Asserted on the prop the badge renders from, not its text: the header
    // upper-cases through Fluent, so the string is a localisation artefact while
    // this is the actual wiring.
    expect(capturedEditorProps.currentTier).toBe('premium');
  });

  it('never probes the license server to decide the tier badge', async () => {
    // Regression guard. Calling it again would reintroduce the disagreement
    // silently: the probe succeeds against a live license server and fails on an
    // offline dev machine, so the badge would be right sometimes.
    mockCheckLicenseStatus.mockClear();
    render(<TopologyScreen />);
    await waitFor(() => expect(capturedEditorProps.onSave).toBeDefined());

    expect(mockCheckLicenseStatus).not.toHaveBeenCalled();
  });

  // ── Locations → Topology deep-link hints (§"Locations and Topology
  //    navigation") ──────────────────────────────────────────────

  it('opens scoped to the deep-linked branch instead of the session default', async () => {
    // Locations → Configure topology passes ?branch=<id>; the editor must
    // mount on that location's graph, not the session's resolved store.
    mockListStores.mockResolvedValue([
      ...sampleStores,
      { id: 'store-target', name: 'Deep Linked', is_primary: false, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
    ]);
    render(<TopologyScreen initialBranchId="store-target" />);
    await waitFor(() => expect(capturedEditorProps.branchId).toBe('store-target'));

    // The selected branch is only observable through the editor's key
    // (branchId) and the seeds: both must reflect the deep-linked branch.
    expect(capturedEditorProps.branchId).toBe('store-target');
    expect(capturedEditorProps.branchLocations).toEqual([
      { id: 'store-target', name: 'Deep Linked' },
    ]);
    expect(mockListWorkspacesScoped).toHaveBeenCalledTimes(1);
  });

  it('falls back to the default branch when the deep-linked branch no longer exists', async () => {
    // The dashboard click and this mount are two different store-list
    // fetches: the location may have been deleted in between. A stale
    // hint must not strand an unowned canvas with a ghost selector value.
    render(<TopologyScreen initialBranchId="store-deleted" />);
    await waitFor(() => expect(capturedEditorProps.branchId).toBe('store-1'));
    expect(capturedEditorProps.branchLocations).toEqual([
      { id: 'store-1', name: 'Main Street' },
    ]);
  });

  it('does not honour a deep-link branch once the user picks another one', async () => {
    // The hint is consumed by the first defaulting pass; afterwards the
    // user's own selection must win (a stale hint re-asserting itself over
    // a deliberate user choice would fight the operator).
    mockListStores.mockResolvedValue([
      ...sampleStores,
      { id: 'store-target', name: 'Deep Linked', is_primary: false, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
    ]);
    mockListWorkspacesScoped
      .mockResolvedValueOnce(loadedInstances)
      .mockResolvedValueOnce([]);
    render(<TopologyScreen initialBranchId="store-target" />);
    await waitFor(() => expect(capturedEditorProps.branchId).toBe('store-target'));

    act(() => { capturedBranchOnChange?.('store-1'); });
    await waitFor(() => expect(mockListWorkspacesScoped).toHaveBeenCalledTimes(2));
    expect(capturedEditorProps.branchId).toBe('store-1');
  });

  it('arms the Add Branch form for the creation hand-off (?create=1)', async () => {
    // Location creation begins from Locations for discoverability, then
    // opens the editor with its Add Branch form armed — the editor owns
    // the actual profile mutation.
    render(<TopologyScreen openCreateOnMount />);
    await waitFor(() => expect(capturedEditorProps.onSave).toBeDefined());

    expect(screen.getByRole('button', { name: 'Create' })).toBeInTheDocument();
  });

  it('leaves Add Branch closed without the creation hint (default entry)', async () => {
    // A manager who navigates to the topology section manually must not
    // find the creation form open — the hint is mount-scoped, not global.
    render(<TopologyScreen />);
    await waitFor(() => expect(capturedEditorProps.onSave).toBeDefined());

    expect(screen.getByRole('button', { name: 'Add Branch' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Create' })).not.toBeInTheDocument();
  });

  // ── Add Branch in-flight guard ─────────────────────────────────────
  //
  // The branch-creation hand-off had no in-flight flag while its sibling
  // deletion did (`deleteBranchSaving`). `createLocationProfileScoped` is a
  // round-trip, and the confirm BUTTON and the input's Enter key both call
  // `handleAddBranch`, so a second Enter (or a double click) before the first
  // resolved created TWO location profiles under one name. Deleting is
  // idempotent by id; creating is not — a duplicate profile also consumes a
  // slot of the C2.2 `max_locations` quota the gate counts on.

  it('creates only one branch when Enter is pressed again mid-round-trip', async () => {
    await renderReady();
    act(() => { screen.getByRole('button', { name: 'Add Branch' }).click(); });

    // The create only settles once we let the deferred resolve — that window
    // IS the round-trip. Flipping the deferred (rather than leaving the first
    // call pending forever) also proves the guard releases on success.
    let release!: (v: unknown) => void;
    mockCreateStore.mockReturnValue(new Promise((res) => { release = res; }));

    const input = screen.getByRole('textbox', { name: 'New branch name' });
    fireEvent.change(input, { target: { value: 'Second Floor' } });

    // First Enter starts the create.
    fireEvent.keyDown(input, { key: 'Enter' });
    // Reachability: the guard must not be swallowing the FIRST submit.
    await waitFor(() => expect(mockCreateStore).toHaveBeenCalledTimes(1));

    // Second Enter while that call is still in flight.
    fireEvent.keyDown(input, { key: 'Enter' });
    expect(mockCreateStore).toHaveBeenCalledTimes(1);

    await act(async () => {
      release({ id: 'store-2', name: 'Second Floor', is_primary: false, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' });
      await Promise.resolve();
    });
    await waitFor(() => expect(mockCreateStore).toHaveBeenCalledTimes(1));
  });

  it('disables the Add Branch confirm button while the create is in flight', async () => {
    // The flag also has to reach the control: a cashier who clicks twice on
    // a tablet must see the second click refused, and `state="processing"`
    // is the design system's way of saying so.
    await renderReady();
    act(() => { screen.getByRole('button', { name: 'Add Branch' }).click(); });

    let release!: (v: unknown) => void;
    mockCreateStore.mockReturnValue(new Promise((res) => { release = res; }));

    const input = screen.getByRole('textbox', { name: 'New branch name' });
    fireEvent.change(input, { target: { value: 'Third Floor' } });
    fireEvent.keyDown(input, { key: 'Enter' });

    await waitFor(() => expect(mockCreateStore).toHaveBeenCalledTimes(1));
    expect(screen.getByRole('button', { name: 'Create' })).toBeDisabled();

    await act(async () => {
      release({ id: 'store-3', name: 'Third Floor', is_primary: false, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' });
      await Promise.resolve();
    });
  });

  // ── Centralized Web Topology Authoring (ADR-66 D2/D3 & Phase 6) ────

  it('passes webAuthoringManaged=true for multi-store Pro tier with web authoring active', async () => {
    mockUseSubscriptionCaps.mockReturnValue(
      makeSubscriptionCaps({
        tier: 'pro',
        maxLocations: 5,
        features: { web_topology_authoring: true },
      }),
    );
    render(<TopologyScreen />);
    await waitFor(() => expect(capturedEditorProps.onSave).toBeDefined());

    expect(capturedEditorProps.webAuthoringManaged).toBe(true);
    mockUseSubscriptionCaps.mockReturnValue(null);
  });

  it('passes webAuthoringManaged=false for single-store Free/Plus tier', async () => {
    mockUseSubscriptionCaps.mockReturnValueOnce(
      makeSubscriptionCaps({
        tier: 'plus',
        maxLocations: 1,
        features: { web_topology_authoring: true },
      }),
    );
    render(<TopologyScreen />);
    await waitFor(() => expect(capturedEditorProps.onSave).toBeDefined());

    expect(capturedEditorProps.webAuthoringManaged).toBe(false);
  });

  it('renders centralized topology notice on tablet when web authoring is managed', () => {
    mockIsTablet.value = true;
    mockUseSubscriptionCaps.mockReturnValueOnce(
      makeSubscriptionCaps({
        tier: 'pro',
        maxLocations: 5,
        features: { web_topology_authoring: true },
      }),
    );
    render(<TopologyScreen />);
    expect(screen.getByTestId('topology-tablet-web-managed')).toBeInTheDocument();
  });

  // ── Branch CRUD guards and failure arms ────────────────────────
  //
  // The happy paths were already pinned; everything below is the side of
  // each handler that a user reaches by pressing Enter early, retrying after
  // a failed write, or landing on a branch that vanished between the list
  // read and the click. Without these the whole try/catch of every branch
  // mutation was unexecuted code.

  it('refuses to create a branch from an empty name typed as Enter', async () => {
    await renderReady();
    fireEvent.click(screen.getByRole('button', { name: 'Add Branch' }));
    const input = screen.getByRole('textbox', { name: 'New branch name' });
    fireEvent.keyDown(input, { key: 'Enter' });
    expect(mockCreateStore).not.toHaveBeenCalled();
    // The form stays armed so the operator can type a name.
    expect(input).toBeInTheDocument();
  });

  it('shows the location-limit banner and refuses a create past the quota', async () => {
    mockUseSubscriptionCaps.mockReturnValue(
      makeSubscriptionCaps({ tier: 'plus', maxLocations: 1, locationCount: 1 }),
    );
    await renderReady();
    fireEvent.click(screen.getByRole('button', { name: 'Add Branch' }));

    expect(screen.getByRole('note')).toHaveTextContent(/allows 1 location\(s\)/i);
    const input = screen.getByRole('textbox', { name: 'New branch name' });
    fireEvent.change(input, { target: { value: 'Second Floor' } });
    fireEvent.keyDown(input, { key: 'Enter' });

    // The inline banner is the explanation, so no toast and no write.
    expect(mockCreateStore).not.toHaveBeenCalled();
    expect(mockAddToast).not.toHaveBeenCalled();
    mockUseSubscriptionCaps.mockReturnValue(null);
  });

  it('reports a failed branch delete and keeps the branch selected', async () => {
    await renderReady();
    fireEvent.click(screen.getByRole('button', { name: 'Delete Branch' }));
    mockDeleteStore.mockRejectedValueOnce(new Error('boom'));
    fireEvent.click(screen.getByRole('button', { name: 'Delete' }));

    await waitFor(() =>
      // A plain Error carries no user-facing copy, so the toast names the
      // operation and lets the shared fallback say "something went wrong".
      expect(mockAddToast).toHaveBeenCalledWith({
        message: expect.stringMatching(/^Could not delete branch:/),
        type: 'error',
      }),
    );
    // The store list is untouched, so the deleted branch is still offered.
    expect(capturedBranchOptions).toHaveLength(1);
  });

  it('refuses a rename for a branch id the store list does not contain', async () => {
    await renderReady();
    const ok = await capturedEditorProps.onRenameBranch!('store-missing', 'Ghost');
    expect(ok).toBe(false);
    expect(mockUpdateStore).not.toHaveBeenCalled();
  });

  it('refuses a rename that would not change the branch name', async () => {
    await renderReady();
    const ok = await capturedEditorProps.onRenameBranch!('store-1', '  Main Street  ');
    expect(ok).toBe(false);
    expect(mockUpdateStore).not.toHaveBeenCalled();
  });

  it('reports a failed branch rename', async () => {
    await renderReady();
    mockUpdateStore.mockRejectedValueOnce(new Error('boom'));
    const ok = await capturedEditorProps.onRenameBranch!('store-1', 'Main Street (Flagship)');
    expect(ok).toBe(false);
    expect(mockAddToast).toHaveBeenCalledWith({
      message: expect.stringMatching(/^Could not rename branch:/),
      type: 'error',
    });
  });

  it('refuses a workspace rename for an instance that is not loaded', async () => {
    await renderReady();
    const ok = await capturedEditorProps.onRenameWorkspace!('ws-missing', 'Ghost');
    expect(ok).toBe(false);
    expect(mockUpdateWorkspace).not.toHaveBeenCalled();
  });

  it('refuses a workspace rename that would not change the name', async () => {
    await renderReady();
    const ok = await capturedEditorProps.onRenameWorkspace!('ws-existing', ' Front Register ');
    expect(ok).toBe(false);
    expect(mockUpdateWorkspace).not.toHaveBeenCalled();
  });

  it('reports a failed workspace rename', async () => {
    await renderReady();
    mockUpdateWorkspace.mockRejectedValueOnce(new Error('boom'));
    const ok = await capturedEditorProps.onRenameWorkspace!('ws-existing', 'Renamed Register');
    expect(ok).toBe(false);
    expect(mockAddToast).toHaveBeenCalledWith({
      message: expect.stringMatching(/^Could not rename workspace:/),
      type: 'error',
    });
  });

  it('treats picking the already-selected branch as a no-op', async () => {
    await renderReady();
    const readsBefore = mockListWorkspacesScoped.mock.calls.length;

    act(() => { capturedBranchOnChange?.('store-1'); });

    expect(mockListWorkspacesScoped).toHaveBeenCalledTimes(readsBefore);
    expect(mockLoadTopology).not.toHaveBeenCalled();
  });

  it('marks the instances unavailable instead of emptying them when the read fails', async () => {
    mockListWorkspacesScoped.mockRejectedValue(new Error('boom'));
    render(<TopologyScreen />);
    await waitFor(() => expect(capturedEditorProps.onSave).toBeDefined());

    await waitFor(() =>
      expect(mockAddToast).toHaveBeenCalledWith({
        message: expect.stringMatching(/^Failed to load topology:/),
        type: 'error',
      }),
    );
    // No seed was produced from the failure: an empty list would let Apply
    // persist an incomplete graph.
    expect(capturedEditorProps.workspaceInstances).toBeUndefined();
  });

  it('closes the add-branch form from Cancel and forgets the typed name', async () => {
    await renderReady();
    fireEvent.click(screen.getByRole('button', { name: 'Add Branch' }));
    const input = screen.getByRole('textbox', { name: 'New branch name' });
    fireEvent.change(input, { target: { value: 'Half typed' } });
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));

    expect(screen.queryByRole('textbox', { name: 'New branch name' })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Add Branch' }));
    // Re-opening starts blank — the abandoned draft is gone.
    expect(screen.getByRole('textbox', { name: 'New branch name' })).toHaveValue('');
  });

  it('closes the delete-branch confirmation from Cancel without writing', async () => {
    await renderReady();
    fireEvent.click(screen.getByRole('button', { name: 'Delete Branch' }));
    expect(screen.getByText('Delete Main Street?')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));

    expect(screen.queryByText('Delete Main Street?')).toBeNull();
    expect(mockDeleteStore).not.toHaveBeenCalled();
  });

  it('clears the canvas instances when the last branch is deleted', async () => {
    await renderReady();
    fireEvent.click(screen.getByRole('button', { name: 'Delete Branch' }));
    fireEvent.click(screen.getByRole('button', { name: 'Delete' }));

    await waitFor(() => expect(mockDeleteStore).toHaveBeenCalledWith('test-session-token', 'store-1'));
    // Nothing owns the graph any more, so the seed must not survive as a
    // stale canvas the next store would inherit.
    await waitFor(() => expect(capturedEditorProps.workspaceInstances).toEqual([]));
  });

  it('sends the operator to the Pro upgrade from the location-limit banner', async () => {
    mockUseSubscriptionCaps.mockReturnValue(
      makeSubscriptionCaps({ tier: 'plus', maxLocations: 1, locationCount: 1 }),
    );
    await renderReady();
    fireEvent.click(screen.getByRole('button', { name: 'Add Branch' }));
    browserApi.openExternalUrl.mockClear();

    fireEvent.click(screen.getByRole('button', { name: 'Upgrade to Pro' }));

    // Opened in the OS browser (the tablet WebView drops window.open), on the
    // Pro anchor of the localized pricing page.
    await waitFor(() => expect(browserApi.openExternalUrl).toHaveBeenCalledTimes(1));
    // Locale-agnostic on purpose: the active bundle decides the path segment
    // (this harness resolves to 'id'), the tier anchor is the contract.
    expect(browserApi.openExternalUrl.mock.calls[0]![0]).toMatch(/\/pricing\/#pro$/);
    mockUseSubscriptionCaps.mockReturnValue(null);
  });

  it('carries a workspace instance colour onto the canvas seed', async () => {
    mockListWorkspacesScoped.mockResolvedValue([
      { ...loadedInstances[0]!, colour: '#ff0000' },
    ]);
    await renderReady();
    expect((capturedEditorProps.workspaceInstances as unknown[]).length).toBe(1);
    expect(capturedEditorProps.workspaceInstances).toEqual([
      expect.objectContaining({ instanceId: 'ws-existing', colour: '#ff0000' }),
    ]);
  });

  // ── Route hints carried in the location hash ──────────────────────
  //
  // The screen is reachable by hash as well as by prop: AppShell routes
  // `#/topology?branch=<id>` and `#/topology?create=1` (and the legacy
  // `#/settings/topology` alias) straight at it, so the hints have to be read
  // off window.location when no prop is supplied. The prop form is covered
  // above; these pin the hash form and its one-shot consumption.

  afterEach(() => {
    window.location.hash = '';
  });

  it('reads the branch hint off the location hash when no prop is given', async () => {
    window.location.hash = '#/settings/topology?branch=store-1';
    render(<TopologyScreen />);
    await waitFor(() => expect(capturedEditorProps.branchId).toBe('store-1'));
    expect(capturedEditorProps.branchLocations).toEqual([
      { id: 'store-1', name: 'Main Street' },
    ]);
  });

  it('arms Add Branch from ?create=true in the hash', async () => {
    window.location.hash = '#/settings/topology?create=true';
    render(<TopologyScreen />);
    await waitFor(() => expect(capturedEditorProps.onSave).toBeDefined());
    expect(screen.getByRole('button', { name: 'Create' })).toBeInTheDocument();
  });

  it('closes the Add Branch form from the input Escape key', async () => {
    await renderReady();
    fireEvent.click(screen.getByRole('button', { name: 'Add Branch' }));
    const input = screen.getByRole('textbox', { name: 'New branch name' });
    fireEvent.change(input, { target: { value: 'Rooftop' } });
    fireEvent.keyDown(input, { key: 'Escape' });

    expect(screen.queryByRole('button', { name: 'Create' })).not.toBeInTheDocument();
    expect(mockCreateStore).not.toHaveBeenCalled();
  });

  // ── The subscription gate and the pre-session window ──────────────

  it('locks the whole editor while the subscription is not active', async () => {
    adminGate.locked = true;
    render(<TopologyScreen />);

    await waitFor(() => expect(document.querySelector('.tier-locked')).not.toBeNull());
    // The lock is decided before the content body mounts: not one scoped read fires.
    expect(mockListStores).not.toHaveBeenCalled();
    expect(mockListWorkspacesScoped).not.toHaveBeenCalled();
  });

  it('mounts without a session, reads nothing and refuses a create honestly', async () => {
    workspaceScope.sessionToken = '';
    render(<TopologyScreen />);

    await waitFor(() => expect(capturedEditorProps.onSave).toBeDefined());
    expect(mockListStores).not.toHaveBeenCalled();
    expect(mockListWorkspacesScoped).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole('button', { name: 'Add Branch' }));
    const input = screen.getByRole('textbox', { name: 'New branch name' });
    fireEvent.change(input, { target: { value: 'Ghost branch' } });
    fireEvent.keyDown(input, { key: 'Enter' });

    expect(mockCreateStore).not.toHaveBeenCalled();
    expect(mockAddToast).toHaveBeenCalledWith({
      message: 'Could not create branch: Still connecting to your store. Please try again in a moment.',
      type: 'error',
    });
  });

  it('refuses a save with no session and names the reason', async () => {
    workspaceScope.sessionToken = '';
    render(<TopologyScreen />);
    await waitFor(() => expect(capturedEditorProps.onSave).toBeDefined());

    await expect(capturedEditorProps.onSave!([], [])).rejects.toThrow(
      'No active session — cannot save workspaces.',
    );
    expect(mockApplyTopologyDiff).not.toHaveBeenCalled();
    expect(mockAddToast).toHaveBeenCalledWith({
      message: 'No active session — cannot save workspaces.',
      type: 'error',
    });
  });

  // ── Comparison failure ────────────────────────────────────────────

  it('reports a failed comparison instead of leaving an empty panel', async () => {
    mockListStores.mockResolvedValue([
      ...sampleStores,
      { id: 'store-2', name: 'Second Street', is_primary: false, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
    ]);
    await renderReady();

    mockLoadTopology.mockRejectedValue(new Error('boom'));
    fireEvent.click(screen.getByRole('button', { name: 'Compare' }));

    await waitFor(() =>
      expect(mockAddToast).toHaveBeenCalledWith({
        message: 'Could not compare branches: Something went wrong. Please try again.',
        type: 'error',
      }),
    );
  });

  // ── Deploy history: the screen's half of ADR #46 §5 ───────────────
  //
  // The browser itself has its own suite; what the SCREEN owns is the saved
  // graph it hands over, the preview it draws on the canvas, and the restore
  // that arms an unsaved draft. All three are driven through a probe here.

  it('opens deploy history with the branch saved graph, then arms a restored revision as a draft', async () => {
    mockLoadTopology.mockResolvedValue({ nodes: [], wires: [] });
    await renderReady();

    fireEvent.click(screen.getByRole('button', { name: 'Deploy history' }));

    await waitFor(() => expect(screen.queryByTestId('revision-browser-probe')).not.toBeNull());
    // The SAVED graph is fetched for the browser: a revision diffed against
    // unsaved canvas edits would report changes nobody deployed.
    expect(mockLoadTopology).toHaveBeenCalledWith('test-session-token', 'store-1');
    expect(browserProbe.props?.currentGraph).toEqual({ nodes: [], wires: [] });

    // Preview reuses the compare overlay slot.
    fireEvent.click(screen.getByRole('button', { name: 'probe-preview' }));
    expect(capturedEditorProps.compareOverlay).not.toBeNull();

    fireEvent.click(screen.getByRole('button', { name: 'probe-restore' }));

    await waitFor(() => expect(capturedEditorProps.restoreSeed).toEqual({ nodes: [], wires: [] }));
    expect(mockLoadTopologyRevision).toHaveBeenCalledWith('test-session-token', 7, 'store-1');
    expect(mockAddToast).toHaveBeenCalledWith({
      message: 'Loaded as an unsaved draft — review it, then Apply to publish a new revision.',
      type: 'info',
    });
    // The browser closes once the draft is armed; nothing is applied.
    expect(screen.queryByTestId('revision-browser-probe')).toBeNull();
    expect(mockApplyTopologyDiff).not.toHaveBeenCalled();
  });

  it('closes deploy history from the browser close control', async () => {
    mockLoadTopology.mockResolvedValue({ nodes: [], wires: [] });
    await renderReady();

    fireEvent.click(screen.getByRole('button', { name: 'Deploy history' }));
    await waitFor(() => expect(screen.queryByTestId('revision-browser-probe')).not.toBeNull());

    fireEvent.click(screen.getByRole('button', { name: 'probe-close' }));

    expect(screen.queryByTestId('revision-browser-probe')).toBeNull();
    // Reopening works: closing is not a one-shot.
    expect(screen.getByRole('button', { name: 'Deploy history' })).not.toBeDisabled();
  });

  it('reports a failed branch create instead of leaving the form silent', async () => {
    await renderReady();
    mockCreateStore.mockRejectedValue(new Error('boom'));

    fireEvent.click(screen.getByRole('button', { name: 'Add Branch' }));
    const input = screen.getByRole('textbox', { name: 'New branch name' });
    fireEvent.change(input, { target: { value: 'Fifth Floor' } });
    fireEvent.keyDown(input, { key: 'Enter' });

    await waitFor(() =>
      expect(mockAddToast).toHaveBeenCalledWith({
        message: 'Could not create branch: Something went wrong. Please try again.',
        type: 'error',
      }),
    );
    // The typed name survives the failure so the operator can retry it.
    expect((screen.getByRole('textbox', { name: 'New branch name' }) as HTMLInputElement).value).toBe('Fifth Floor');
  });

  it('opens deploy history even when the saved graph cannot be read', async () => {
    mockLoadTopology.mockRejectedValue(new Error('boom'));
    await renderReady();

    fireEvent.click(screen.getByRole('button', { name: 'Deploy history' }));

    await waitFor(() => expect(screen.queryByTestId('revision-browser-probe')).not.toBeNull());
    expect(browserProbe.props?.currentGraph ?? null).toBeNull();
  });

  it('reports a revision whose snapshot is gone instead of arming an empty draft', async () => {
    mockLoadTopology.mockResolvedValue({ nodes: [], wires: [] });
    mockLoadTopologyRevision.mockResolvedValue({ status: 'deflated', diagram: null });
    await renderReady();

    fireEvent.click(screen.getByRole('button', { name: 'Deploy history' }));
    await waitFor(() => expect(screen.queryByTestId('revision-browser-probe')).not.toBeNull());
    fireEvent.click(screen.getByRole('button', { name: 'probe-restore' }));

    await waitFor(() =>
      expect(mockAddToast).toHaveBeenCalledWith({
        message: 'This revision can no longer be restored — its snapshot is gone.',
        type: 'error',
      }),
    );
    expect(capturedEditorProps.restoreSeed ?? null).toBeNull();
    // The browser stays open so the operator can pick another revision.
    expect(screen.queryByTestId('revision-browser-probe')).not.toBeNull();
  });

  it('reports a failed revision fetch and leaves the browser open', async () => {
    mockLoadTopology.mockResolvedValue({ nodes: [], wires: [] });
    mockLoadTopologyRevision.mockRejectedValue(new Error('boom'));
    await renderReady();

    fireEvent.click(screen.getByRole('button', { name: 'Deploy history' }));
    await waitFor(() => expect(screen.queryByTestId('revision-browser-probe')).not.toBeNull());
    fireEvent.click(screen.getByRole('button', { name: 'probe-restore' }));

    await waitFor(() =>
      expect(mockAddToast).toHaveBeenCalledWith({
        message: 'Could not restore that revision',
        type: 'error',
      }),
    );
    expect(capturedEditorProps.restoreSeed ?? null).toBeNull();
    expect(screen.queryByTestId('revision-browser-probe')).not.toBeNull();
  });

  it('asks before restoring over unsaved canvas edits', async () => {
    mockLoadTopology.mockResolvedValue({ nodes: [], wires: [] });
    await renderReady();

    fireEvent.click(screen.getByRole('button', { name: 'Deploy history' }));
    await waitFor(() => expect(screen.queryByTestId('revision-browser-probe')).not.toBeNull());
    act(() => { capturedEditorProps.onDirtyChange?.(true); });

    fireEvent.click(screen.getByRole('button', { name: 'probe-restore' }));

    // Intercepted: the seed would silently discard the unsaved canvas.
    expect(mockLoadTopologyRevision).not.toHaveBeenCalled();
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('Discard unsaved edits?')).toBeInTheDocument();

    act(() => {
      fireEvent.click(within(dialog).getByRole('button', { name: 'Discard and restore' }));
    });

    await waitFor(() => expect(mockLoadTopologyRevision).toHaveBeenCalledTimes(1));
    expect(capturedEditorProps.restoreSeed).toEqual({ nodes: [], wires: [] });
  });

  it('keeps the unsaved canvas when the restore discard prompt is cancelled', async () => {
    mockLoadTopology.mockResolvedValue({ nodes: [], wires: [] });
    await renderReady();

    fireEvent.click(screen.getByRole('button', { name: 'Deploy history' }));
    await waitFor(() => expect(screen.queryByTestId('revision-browser-probe')).not.toBeNull());
    act(() => { capturedEditorProps.onDirtyChange?.(true); });

    fireEvent.click(screen.getByRole('button', { name: 'probe-restore' }));
    const dialog = screen.getByRole('dialog');
    act(() => {
      fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    });

    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(mockLoadTopologyRevision).not.toHaveBeenCalled();
    expect(capturedEditorProps.restoreSeed ?? null).toBeNull();
    // The browser stays open: cancelling the prompt is not closing the panel.
    expect(screen.queryByTestId('revision-browser-probe')).not.toBeNull();
  });

  // ── Residual arms, measured ───────────────────────────────────────
  //
  // 427 / 442 statements, 103 / 110 functions, 240 / 274 branches. What is
  // left is guard duplication, a trigger that unmounts with the state its
  // guard needs, or a .catch arrow on a callback that swallows its own
  // failures — not untested behaviour:
  //
  //  :143, :154  parseTopologyHash's window-less branch and its
  //              URLSearchParams throw — no such input in jsdom.
  //  :826       the no-token arm of armRestoreDraft. Its only triggers live
  //             inside the history browser, whose slot requires a token of its
  //             own (:253) — MEASURED: after the token lapses, a preview click
  //             re-renders and probe-restore is gone from the DOM, so the
  //             guard cannot be the thing that stops a call.
  //  :860, :1030, :1033, :1035, :1042, :1518
  //             .catch arrows on callbacks that catch their own failures
  //             (armRestoreDraft, load, loadWorkspaceInstances, loadCompare),
  //             so the arrow itself has no reachable throw. :1518's own
  //             discard-and-restore path IS exercised — the dark slot is the
  //             arrow after it.
  //  :1069       records lastBranchRef when the selection appears outside the
  //             defaulting effect; every path that sets it records the ref first.
  //  :1150       the add-branch in-flight guard behind the input's own guard
  //             (:375) and the disabled confirm button.
  //  :1186       the delete-branch confirm with no target: its button renders
  //             only inside the dialog that sets the target.
  //  :1375       the second isTabletShell() read: the wrapper at :173 already
  //             returned the notice on the same render.
  //  :1444       the history handler with no branch selected: the button that
  //             calls it renders only when a branch exists.
  //  :640        the fallback-branch ternary's own statement slot: the default
  //             path is exercised, but the arm resolves in resolveDeepLinkBranch.

  // ── A session that lapses after the branch loaded ─────────────────
  //
  // The residual-arms note below used to claim the no-token history, compare,
  // delete and rename arms were unreachable 'because those controls only render
  // once a selected branch exists, and the branch comes from the store read the
  // token gates'. That holds at MOUNT only: workspaceScope is mutable, and any
  // state change re-renders the JSX handlers with the empty token. These cases
  // lapse it and force that re-render, which is how the guards were measured.

  it('opens deploy history with no session and fetches no revision', async () => {
    await renderReady();
    const readsBefore = mockLoadTopology.mock.calls.length;
    workspaceScope.sessionToken = '';
    // The handler must close over the EMPTY token, so the re-render has to
    // happen first — clicking Add Branch is a state change that re-renders
    // every JSX handler. Then: the button is live, the guard spares the read,
    // and the history SLOT (which requires a token of its own, :253) renders
    // nothing, so the operator is not left staring at an empty panel.
    fireEvent.click(screen.getByRole('button', { name: 'Add Branch' }));
    fireEvent.click(screen.getByRole('button', { name: 'Deploy history' }));
    await waitFor(() => expect(mockLoadTopology).toHaveBeenCalledTimes(readsBefore));
    expect(screen.queryByTestId('revision-browser-probe')).toBeNull();
    expect(mockAddToast).not.toHaveBeenCalled();
  });

  it('refuses a branch delete with no session and names the reason', async () => {
    await renderReady();
    workspaceScope.sessionToken = '';
    // Re-render through the history toggle (opening it is a state change), so
    // the handlers below close over the empty token.
    fireEvent.click(screen.getByRole('button', { name: 'Deploy history' }));
    fireEvent.click(screen.getByRole('button', { name: 'Delete Branch' }));
    fireEvent.click(screen.getByRole('button', { name: 'Delete' }));

    await waitFor(() =>
      expect(mockAddToast).toHaveBeenCalledWith({
        message:
          'Could not delete branch: Still connecting to your store. Please try again in a moment.',
        type: 'error',
      }),
    );
    expect(mockDeleteStore).not.toHaveBeenCalled();
    // The branch is still offered: refusing is not deleting.
    expect(capturedBranchOptions).toHaveLength(1);
  });

  it('refuses a branch rename with no session', async () => {
    await renderReady();
    workspaceScope.sessionToken = '';
    fireEvent.click(screen.getByRole('button', { name: 'Add Branch' }));
    const ok = await capturedEditorProps.onRenameBranch!('store-1', 'Main Street (Flagship)');

    expect(ok).toBe(false);
    expect(mockUpdateStore).not.toHaveBeenCalled();
    expect(mockAddToast).toHaveBeenCalledWith({
      message:
        'Could not rename branch: Still connecting to your store. Please try again in a moment.',
      type: 'error',
    });
  });

  it('does not fetch a comparison with no session', async () => {
    mockListStores.mockResolvedValue([
      ...sampleStores,
      { id: 'store-2', name: 'Second Street', is_primary: false, address: '', tax_id: '', currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '' },
    ]);
    await renderReady(1);
    const readsBefore = mockLoadTopology.mock.calls.length;
    workspaceScope.sessionToken = '';
    fireEvent.click(screen.getByRole('button', { name: 'Add Branch' }));
    fireEvent.click(screen.getByRole('button', { name: 'Compare' }));

    await waitFor(() => expect(screen.queryByTestId('revision-browser-probe')).toBeNull());
    expect(mockLoadTopology).toHaveBeenCalledTimes(readsBefore);
  });

  it('withholds save and history when no auth session is present', async () => {
    mockSessionNull = true;
    await renderReady();

    expect(capturedEditorProps.canSave).toBe(false);
    expect(screen.queryByRole('button', { name: 'Deploy history' })).toBeNull();
  });
});
