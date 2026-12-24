# shared-ui/locales/multi-store.ftl — Multi-store dashboard

multi-store-dashboard-title = Multi-Store Dashboard
multi-store-stat-total-stores = Total Stores
multi-store-stat-active-terminals = Active Terminals
multi-store-stat-online-terminals = Online Terminals
multi-store-stat-total-terminals = Total Terminals
multi-store-section-stores = Stores
multi-store-badge-primary = Primary
multi-store-btn-set-primary = Set as Primary
multi-store-btn-set-primary-label = Set { $name } as primary store
multi-store-btn-delete = Delete
multi-store-btn-delete-label = Delete { $name }
multi-store-label-address = Address
multi-store-label-tax-id = Tax ID
multi-store-label-currency = Currency
multi-store-label-timezone = Timezone
multi-store-label-terminals = Terminals
multi-store-section-stores-overview = Stores overview
multi-store-section-terminal-status = Terminal status
multi-store-error-load = Failed to load data
# A refused Set-as-Primary / Delete. Both used to fail silently, so the click did nothing
# with no explanation — the badge and the row simply stayed where they were.
multi-store-error-set-primary = Could not set this store as primary — please try again
multi-store-error-delete = Could not delete this store — please try again

# ── Locations → Topology entry points (todo-global-saas-2 §"Locations and
# Topology navigation") ──
multi-store-btn-add-location = Add location
multi-store-btn-add-location-aria = Add a new location in the topology editor
multi-store-btn-details = View details
multi-store-btn-details-label = View details of { $name }
multi-store-btn-configure-topology = Configure topology
multi-store-btn-configure-topology-label = Configure topology for { $name }
# The tablet reaches this dashboard (read-only Locations) but not the topology
# editor, so it says where authoring lives instead of offering a dead door.
multi-store-topology-desktop-only = Location setup needs the desktop app.
multi-store-details-close = Close
multi-store-details-close-aria = Close location details

# ── Topology Editor ──

topology-builder-title = Visual Store & Workspace Topology Builder
topology-editor-sections = Editor sections

topology-apply-changes = Apply Topology
# Confirmation popup
topology-apply-confirm-title = Confirm Topology Changes
topology-apply-confirm-created = Created
topology-apply-confirm-updated = Updated
topology-apply-confirm-archived = Archived
topology-apply-confirm-type-changed = Type Changed
topology-apply-confirm-no-changes = No workspace changes detected.
topology-apply-confirm-note-label = What changed?
topology-apply-confirm-note-optional = optional
topology-apply-confirm-note-placeholder = e.g. Opened the Pos Kota counter; moved Gudang to back-room routing
topology-apply-confirm-note-count = { $count } / { $max }
topology-apply-confirm-pin-label = Enter your PIN to confirm
topology-apply-confirm-pin-placeholder = PIN
topology-apply-confirm-pin-error = Incorrect PIN. Please try again.
topology-apply-confirm-pin-remember = Remember PIN for this session
topology-apply-confirm-cancel = Cancel
topology-apply-confirm-apply = Apply
topology-apply-confirm-verifying = Verifying…
topology-apply-confirm-scope-session = Session store
topology-apply-confirm-scope-target = Target store
topology-apply-confirm-scope-mismatch = Session store differs from Branch Location store. Workspace CRUD will target the Branch Location's store.

topology-history-open = Deploy history
# ── ADR #46: deploy history browser ────────────────────────────
topology-rev-browser-title = Deploy History
topology-rev-browser-close = Close deploy history
topology-rev-browser-loading = Loading history…
topology-rev-browser-loading-one = Loading 1 revision…
topology-rev-browser-error-detail = Could not load this revision
topology-rev-browser-empty = Nothing has been applied to this branch yet.
topology-rev-browser-no-note = No note
topology-rev-browser-counts = { $nodes } nodes · { $wires } wires
topology-rev-browser-pruned = Snapshot pruned — record kept
topology-rev-browser-pin = Pin this deploy
topology-rev-browser-unpin = Unpin this deploy
topology-rev-browser-detail-title = Revision { $revision }
topology-rev-browser-deflated-body = This deploy is recorded but its graph was pruned by retention, so it cannot be previewed or restored. Published by { $by }.
topology-rev-browser-not-found = This revision is no longer present.
topology-rev-browser-identical = Same configuration as now
topology-rev-browser-geometry = { $moved } moved, { $rerouted } rerouted
topology-rev-browser-diff-summary = { $count } changes since this deploy
topology-rev-browser-preview = Show on canvas
# ── ADR #46 Phase 2: restore-to-draft (§5) + pruned-snapshot messaging (§4, §7) ──
topology-rev-browser-restore = Restore to editor
topology-rev-browser-restoring = Loading draft…
topology-rev-browser-restore-aria = Load revision { $revision } onto the editor as an unsaved draft
topology-rev-browser-restore-notice = Loaded as an unsaved draft — review it, then Apply to publish a new revision.
topology-rev-browser-restore-unavailable = This revision can no longer be restored — its snapshot is gone.
topology-rev-browser-deflated-remedy = Pin a deploy (★) to keep its snapshot restorable however busy the branch gets.
topology-rev-browser-old-contract = This deploy was recorded under contract version { $version }; today's is { $current }. Restoring loads it as a draft and Apply re-validates it against today's rules.
topology-restore-discard-title = Discard unsaved edits?
topology-restore-discard-body = The editor canvas has changes that are not applied. Restoring a revision onto it will discard them.
topology-restore-discard-confirm = Discard and restore
topology-apply-permission-tooltip = Applying topology changes requires the topology:write permission.
topology-readonly-note = View-only — saving topology changes requires the topology:write permission.
topology-rename-permission-error = Renaming topology items requires the topology:write permission.
topology-rack-add-title = Add Nodes
topology-workspace-types-title = Workspace Types
topology-other-nodes-title = Other Nodes
topology-rack-edit-title = Edit
topology-tool-store = + Store Node
topology-tool-store-desc = Store Branch Profile
topology-tool-restaurant-pos = + Restaurant POS
topology-tool-restaurant-pos-desc = Restaurant checkout workspace
topology-tool-retail-pos = + Retail POS
topology-tool-retail-pos-desc = Retail checkout workspace
topology-tool-kds = + KDS
topology-tool-kds-desc = Kitchen display workspace
topology-tool-warehouse-workspace = + Warehouse
topology-tool-warehouse-workspace-desc = Inventory storage workspace
topology-tool-warehouse = + Stock Room
topology-tool-hardware = + Hardware Node
topology-tool-hardware-desc = Printer / KDS Peripheral
topology-lock-pro = Pro
topology-delete-selected = Delete Selected Element
topology-undo = Undo (Ctrl+Z)
topology-redo = Redo (Ctrl+Y)
topology-zoom-in = Zoom in
topology-fit-all = Fit All
topology-minimap-hide = Hide Minimap
topology-minimap-show = Show Minimap
topology-reset-view = Reset View
topology-zoom-out = Zoom out
topology-zoom-level-aria = Zoom level ({ $count }%)
topology-zoom-slider-aria = Zoom level
topology-empty-state-title = Build your store topology
topology-empty-state-body = Click a tool in the palette (or press 1–4 with the canvas focused) to add a node. Connect nodes with the port sockets on each card.
topology-unsaved = Unsaved changes
topology-apply-workspace-diff = { $created } created · { $updated } updated · { $archived } archived · { $typeChanged } type-changed · rev { $from } → { $to }
topology-compare-open = Compare
topology-compare-title = Compare branches
topology-compare-close = Close
topology-compare-other-label = Compare with
topology-compare-loading = Comparing…
topology-compare-load-error = Could not compare branches
topology-compare-counts = { $onlyInCurrent } workspaces only here · { $onlyInOther } only in { $otherBranch } · { $differ } differ
topology-compare-only-here = Only here: { $names }
topology-compare-only-there = Only in { $otherBranch }: { $names }
topology-compare-differing = Differing: { $names }
topology-compare-none = No differences
topology-compare-focus = Focus on differences
topology-minimap-aria = Canvas minimap — click or drag to move the view
topology-status-selection = { $count } selected
topology-context-zoom-selection = Zoom to Selection
topology-rack-view-title = View
topology-wire-routing-toggle = Elbow wires
topology-bends-override-note = Bends override routing on bent wires
topology-finder-aria = Find node
topology-finder-placeholder = Search nodes…
topology-finder-no-matches = No nodes match
topology-auto-layout = Auto-layout
topology-layout-announce = Topology arranged automatically
topology-rack-share-title = Share
topology-export = Export
topology-import = Import
topology-save-template = Save template
topology-template-name-placeholder = Template name
topology-template-save = Save
topology-templates = Templates
topology-template-load = Load
topology-template-delete = Delete
topology-rack-delete-empty = Select a node or wire to delete
topology-export-desc = Download as JSON
topology-import-desc = Load from JSON file
topology-no-templates = No saved templates
topology-toast-export-copied = Topology copied to clipboard
topology-toast-import-ok = Topology imported
topology-toast-import-invalid = Clipboard does not contain a valid topology
topology-toast-clipboard-unavailable = Clipboard is not available
topology-toast-template-saved = Template saved
topology-toast-template-deleted = Template deleted
topology-pan-tool-toggle = Pan tool
topology-wire-labels-toggle = Wire labels
topology-snap-announce = Aligned
topology-duplicate-announce = Duplicate created
topology-duplicate-cancel-announce = Duplicate cancelled
topology-selection-announce = { $name } selected
topology-selection-wire-announce = Wire selected
topology-selection-clear-announce = Selection cleared
topology-context-rename = Rename
topology-action-active = Active
topology-action-disabled = Disabled
topology-action-properties = Properties
topology-action-disconnect = Disconnect
topology-context-duplicate = Duplicate
topology-context-delete-wire = Delete wire
topology-context-rename-wire = Rename wire
topology-wire-rename-placeholder = Wire label
topology-snap-toggle = Snap to grid
topology-apply-blocked = Apply blocked — { $count } issue(s) to fix in the panel
topology-validation-details = Issues ({ $count })
topology-validation-panel-aria = Diagram issues
topology-validation-dismiss = Dismiss
topology-validation-add-stock-wire = Add stock wire
topology-node-stock-wire-hint = Connect a workspace's Stock Out or another Warehouse's output to this Warehouse's Stock In.
topology-context-add-title = Add Node
topology-context-select-all = Select All
topology-context-selection-title = { $count } selected
topology-context-clear-selection = Clear selection
topology-align-aria = Align & distribute
topology-align-left = Align left
topology-align-hcenter = Align horizontal centers
topology-align-right = Align right
topology-align-top = Align top
topology-align-vcenter = Align vertical centers
topology-align-bottom = Align bottom
topology-distribute-h = Distribute horizontally
topology-distribute-v = Distribute vertically
topology-confirm-delete-node-title = Delete Node
topology-confirm-delete-wire-title = Delete Wire
topology-confirm-delete-node-msg = This node has connected wires. Deleting it will remove all its wires too. This action cannot be undone.
topology-confirm-delete-wire-msg = Delete this wire connection? This action cannot be undone.
topology-confirm-delete-many-title = Delete { $count } Nodes
topology-confirm-delete-many-msg = Delete these { $count } nodes and all of their wires? This action cannot be undone.
topology-confirm-delete-label = Delete
topology-inspector-node-name = Name
topology-inspector-subtitle = Subtitle / Location
topology-inspector-section-identity = Identity
topology-inspector-section-location = Branch Location
topology-inspector-section-warehouse = Warehouse
topology-inspector-section-actions = Actions
topology-inspector-address = Address
topology-inspector-address-placeholder = Street address, city
topology-inspector-currency = Currency
topology-inspector-timezone = Timezone
topology-inspector-timezone-placeholder = Select a timezone…
topology-inspector-timezone-asia-jakarta = Asia/Jakarta (WIB, +07:00)
topology-inspector-timezone-asia-makassar = Asia/Makassar (WITA, +08:00)
topology-inspector-timezone-asia-jayapura = Asia/Jayapura (WIT, +09:00)
topology-inspector-tax-id = Tax ID
topology-inspector-tax-id-placeholder = e.g. 1234567890
topology-inspector-device-type = Device Type
topology-inspector-device-address = Connection Address
topology-inspector-device-address-placeholder = IP or hostname
topology-inspector-duplicate = Duplicate
topology-inspector-delete = Delete
topology-inspector-anchor-label = Anchor
topology-tier-suffix = { $tier } TIER
topology-toast-multi-warehouse = Warehouse nodes require a Premium Tier license.
topology-warehouse-excess-badge = { $count } Warehouses — 1 allowed
topology-branch-excess-badge = { $count } Branch Locations — 1 allowed
topology-warehouse-quota = Warehouses: { $count } / { $limit }
topology-warehouse-quota-over = Warehouses over plan limit: { $count } / { $limit }
topology-warehouse-quota-unlimited = Warehouses: { $count } (unlimited)
topology-overlap-badge = Overlapping card
topology-tier-capacity-notice = Warehouse capacity numbers are saved but not enforced on your current plan — upgrade to Premium to use capacity limits.
topology-toast-wire-duplicate = A wire already connects these ports.
topology-toast-fallback-warehouse = Multi-warehouse stock deduction fallback wires require a Pro Tier license.
topology-toast-load-error = Failed to load topology
topology-toast-restore-error = Could not restore that revision
topology-wire-incompatible = These connectors cannot be connected.
topology-relationship-picker-title = Choose connection type
topology-relationship-picker-cancel = Cancel
topology-relationship-stock-routing = Stock routing
topology-relationship-inventory-transfer = Transfer
topology-relationship-location = Location
topology-relationship-ticket-routing = Ticket routing
topology-relationship-hardware-connection = Device connection
topology-relationship-operation = Operation
topology-relationship-generic = Generic
topology-wire-label-transfer = Transfer
topology-wire-label-ticket = Ticket Print
topology-canvas-aria-label = Topology editor canvas. Use arrow keys to nudge selected nodes, Ctrl+Z to undo.
topology-new-store = New Store
topology-new-store-subtitle = Branch
topology-new-workspace = New Workspace
topology-new-workspace-subtitle = Register
topology-new-warehouse = New Warehouse
topology-new-warehouse-subtitle = Storage
topology-new-hardware = New Hardware
topology-new-hardware-subtitle = Peripheral
topology-new-ready = Ready
topology-ws-type-store-pos = Retail POS
topology-ws-type-restaurant-pos = Restaurant POS
topology-ws-type-kds = Kitchen Display (KDS)
topology-ws-type-warehouse = Warehouse
topology-node-type-store = Branch Location
topology-node-type-workspace = Workspace
topology-node-type-warehouse = Warehouse
topology-node-type-hardware = Hardware Device
topology-typedesc-store-pos = Point of sale terminal for retail transactions and checkout
topology-typedesc-restaurant-pos = Restaurant ordering terminal with table and kitchen routing
topology-typedesc-kds = Kitchen display for order preparation and kitchen routing
topology-typedesc-warehouse = Inventory storage for stock deduction and branch transfers
topology-typedesc-admin = Administrative back-office and configuration terminal
topology-typedesc-store = Physical branch store location root
topology-typedesc-hardware = Hardware peripheral device connected to terminals
topology-hardware-thermal-receipt = Thermal Receipt Printer
topology-hardware-thermal-kitchen = Kitchen Printer
topology-hardware-barcode-scanner = Barcode Scanner
topology-hardware-cash-drawer = Cash Drawer
topology-hardware-display-customer = Customer Display

# ── Aria labels & tooltips ──
topology-node-drag-hint = Drag to move
topology-node-status-ok = Configured correctly
topology-wire-toggle-aria = Toggle wire direction

topology-wire-toggle-hint =
    Click to cycle direction (one-way → reverse → two-way)
topology-inspector-close-aria = Close properties panel
topology-inspector-hardware-title = Hardware Device
topology-inspector-save-error = Could not save branch location
topology-warehouse-settings-title = Warehouse Settings
topology-warehouse-capacity = Capacity
# Shown on non-Pro tiers where the capacity inputs are disabled (round 78).
topology-warehouse-capacity-locked-hint = Upgrade to Pro to set capacity limits.
topology-warehouse-capacity-desc = Max items this Warehouse can hold
topology-warehouse-low-stock-threshold = Low-Stock Threshold
topology-warehouse-low-stock-desc = Alert when stored stock drops to or below this count
topology-warehouse-stock = Current Stock
topology-warehouse-stock-desc = Items currently stored in this Warehouse
topology-ws-type-select-aria = Select workspace type
# $name (String) — node display name · $port (String) — port position (top/right/bottom/left)
topology-port-aria = { $name } { $port } port
topology-port-location-out = Location
topology-port-location-in = Location
topology-port-location-out-aria = { $name } Location port
topology-port-workspace-out = Operation
topology-port-operation-in = Operation
topology-port-operation-in-aria = { $name } Operation port
topology-port-stock-in = Stock In
topology-port-stock-out = Stock Out
topology-port-transfer-in = Transfer In
topology-port-transfer-out = Transfer Out
topology-port-operation-out = Operation
topology-port-ticket-in = Ticket In
topology-port-ticket-out = Ticket Out
topology-port-ticket-out-aria = { $name } Ticket port
topology-port-device-out = Device Out
topology-port-generic-in = Input
topology-port-generic-out = Output
topology-port-input-only = Input connectors receive connections; choose an output connector first.
topology-field-name = Name
topology-field-name-aria = Edit { $name } name
topology-field-enabled = Enabled
topology-field-enabled-aria = Toggle { $name } enabled state
topology-port-location-in-aria = { $name } Location port
topology-validation-unsupported-schema = This topology schema version is not supported.
topology-validation-missing-branch = Add exactly one Branch Location node.
topology-validation-multiple-branches = Keep exactly one Branch Location node in this graph.
topology-validation-branch-identity = This Branch Location is missing its store profile identity.
topology-validation-duplicate-node = Node IDs must be unique.
topology-validation-invalid-purpose = This workspace purpose is not supported by its technical type.
topology-validation-missing-location = Connect this workspace to a Branch Location using Location In.
topology-validation-multiple-location = A workspace can have only one Location In wire.
topology-validation-missing-operation = Connect this KDS to a Restaurant POS using Operation In.
topology-validation-invalid-operation-source = Operation In must receive operation-out from a Restaurant POS.
topology-validation-invalid-semantic-connection = This wire uses an incompatible port and relationship type.
topology-validation-cycle = Topology contains a directed cycle. Remove one operational wire.
topology-validation-ambiguous-legacy-wire = This older wire cannot be identified safely. Delete and reconnect it using the labeled ports.
topology-migration-title = Migrate legacy connections
topology-migration-description = These older connections cannot be identified safely. Choose what each one means so the diagram can be applied. Connections with no compatible meaning must be deleted and recreated with the labeled ports.
topology-migration-select-aria = Connection from { $from } to { $to }
topology-migration-delete = Delete this wire
topology-migration-later = Later
topology-migration-resolve = Resolve
topology-migration-announce = Legacy connections resolved
topology-validation-multiple-operation = A KDS can have only one Operation In wire.
topology-validation-invalid-location = This is not a valid Branch Location to Workspace wire.
topology-validation-duplicate-wire = This semantic connection is duplicated.
topology-validation-unknown-wire-endpoint = This wire references a node that is not in the graph.
topology-validation-warehouse-at-capacity = Warehouse is at or over capacity — route stock elsewhere first.
topology-validation-warehouse-missing-stock-routing = This Warehouse has room but no stock is routed to it — connect a workspace with Stock routing.
topology-validation-missing-warehouse-input = This Warehouse must connect to exactly one Location or Retail POS Operation input.
topology-validation-multiple-warehouse-inputs = This Warehouse can have only one primary connection: Location or Retail POS Operation.
topology-validation-multiple-ticket-inputs = A ticket device can receive tickets from only one source.
topology-validation-invalid-warehouse-operation-source = Warehouse Operation In must receive an Operation feed from Retail POS.
topology-workspace-purpose-label = Purpose
topology-workspace-technical-type-label = Technical type
topology-workspace-purpose-selector-label = Workspace purpose
topology-workspace-purpose-selector-aria = Select workspace purpose
topology-purpose-general = General
topology-purpose-checkout = Checkout
topology-purpose-returns = Returns
topology-purpose-dining-room = Dining room
topology-purpose-kitchen-hot-line = Kitchen hot line
topology-purpose-stock-control = Stock control
topology-purpose-receiving = Receiving

# ── Peer group (multi-POS Phase 2) ──
topology-workspace-peer-group-label = Peer group
topology-workspace-peer-group-placeholder = e.g. Front Counter
topology-peer-group-badge = Peer group: { $group }

# ── Toast messages ──
topology-toast-save-error = Failed to save topology
topology-toast-revision-conflict = The topology changed elsewhere — loaded the latest version. Re-apply your changes.
topology-toast-no-session = No active session — cannot save workspaces.
topology-toast-saved = Topology saved: { $created } created · { $updated } updated · { $archived } archived · { $typeChanged } type-changed.
topology-apply-status-saving = Saving topology changes…

# ── Canvas HUD (aria-hidden decorative text) ──
topology-branch-selector-label = Branch
topology-branch-selector-aria = Select topology branch
topology-branch-selector-empty = No branches yet
topology-branch-selector-unavailable = Branches unavailable
topology-branch-add = Add Branch
topology-branch-add-name-placeholder = New branch name
topology-branch-add-confirm = Create
topology-branch-add-cancel = Cancel
topology-branch-add-error = Could not create branch
topology-branch-session-pending = Still connecting to your store. Please try again in a moment.
topology-branch-delete = Delete Branch
topology-branch-delete-confirm = Delete { $name }?
topology-branch-delete-confirm-btn = Delete
topology-discard-changes-title = Discard unsaved changes?
topology-discard-changes-msg = "{ $name }" has unsaved changes. Switching branches will discard them.
topology-discard-changes-confirm = Discard & switch
topology-branch-delete-error = Could not delete branch
topology-branch-rename-label = Rename branch
topology-branch-rename-placeholder = Branch name
topology-branch-rename-error = Could not rename branch
topology-workspace-rename-label = Rename workspace
topology-workspace-rename-placeholder = Workspace name
topology-workspace-rename-error = Could not rename workspace
topology-hud-nodes = { $count } { $count ->
    [one] node
   *[other] nodes
}
topology-hud-wires = { $count } { $count ->
    [one] wire
   *[other] wires
}

# ── Wire labels ──
topology-wire-label-connected = Connected
topology-wire-label-stock-deduct = Stock Deduct (P{ $priority })
topology-wire-label-fallback = Fallback (P{ $priority })

# C2.2: second-location gate (Plus→Pro) + Pro 2-location cap nudge (Pro→Premium).
location-limit-upgrade-pro = Your plan allows { $max } location(s). Upgrade to Pro to add more locations.
location-limit-upgrade-cta = Upgrade to Pro
location-limit-upgrade-premium = Opening a 3rd location? Upgrade to Premium for up to 5 locations.
location-limit-upgrade-premium-cta = Upgrade to Premium

# W7-A: per-location ticket prefix (frozen-at-stamping contract — D16).
multi-store-prefix-title = Ticket prefix
multi-store-prefix-label = Prefix
multi-store-prefix-warning = The prefix is copied onto each ticket when it is stamped: changing it here affects only FUTURE tickets — existing ones keep the prefix they were stamped with.
multi-store-prefix-hint = Empty = no prefix (tickets number bare). Uppercased on save; renders as PREFIX123.
multi-store-prefix-save = Save prefix
multi-store-prefix-save-aria = Save ticket prefix
multi-store-prefix-saved = Saved. Future tickets: { $prefix }123
multi-store-prefix-error-load = Could not read the ticket prefix.
multi-store-prefix-error-save = Could not save the ticket prefix.

# Tablet withdrawal (plan-tablet-homescreen-settings.md §5.1): the deep link
# must explain itself instead of mounting an editor that cannot load or save.
topology-tablet-unavailable-title = Topology authoring needs the desktop
topology-tablet-unavailable-body = Store layout editing runs on the desktop app. This tablet keeps read-only Locations and every checkout surface.

# Centralized Web Topology Authoring (ADR-66 / Phase 4 & Phase 6)
topology-web-managed-notice = Managed via Web Dashboard (Read-Only)
topology-tablet-web-managed-title = Centralized Topology Authoring
topology-tablet-web-managed-body = Store layout is managed remotely via the Web Dashboard. This tablet runs on the latest synchronized revision.
