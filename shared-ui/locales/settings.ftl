# shared-ui/locales/settings.ftl — Settings page, setup wizard, sync

# Setup Wizard
# ── License: over-quota remediation (§J) ──
settings-license-quota-title = Quota status
settings-license-quota-intro = Resources measured against the { $tier } tier quotas — the same numbers the creation gates enforce.
settings-license-quota-ok = Everything is within quota.
settings-license-quota-over-aria = Over-quota resources
settings-license-quota-over-heading = Over quota — archive or upgrade
settings-license-quota-over-line = { $current } of { $limit } — { $excess } over
settings-license-quota-guidance = Archive unused resources in the relevant screen, or upgrade the tier to raise the limits. Nothing was deleted automatically.
settings-license-quota-load-failed = Could not load the quota assessment.
settings-license-quota-refresh = Refresh
settings-license-quota-dim-locations = Locations
settings-license-quota-dim-pos-registers = POS terminals
settings-license-quota-dim-warehouses = Warehouse stock points
settings-license-quota-dim-staff = Staff accounts
settings-license-quota-dim-products = Products
# §J B3 — the per-location KDS cap. It has no tenant-global usage row, so it
# needs a label of its own even though it is not a QuotaDimension in the
# tenant-global sense.
settings-license-quota-dim-kds-screens = KDS screens (this location)
# Marker S4 — the per-store topology-node aggregate: one row per store counting
# its non-archived instances against the SUM of the per-location caps, over the
# moment ≥1 instance had to be quota-suspended. Read-computed, never persisted.
settings-license-quota-dim-topology-nodes = Topology nodes (this store)
# §J B3 — rows capped per location rather than per tenant.
settings-license-quota-loc-aria = Per-location quota limits
settings-license-quota-loc-title = Per-location limits
# B1's generic failure line gained a reason slot, because a refused store id
# and a dropped connection need different answers from the owner. The reason is
# the ERR-05/06 KIND-MAPPED message, never the backend's own sentence — which
# row it refers to is carried by the store id the card prints beside this line.
settings-license-quota-remedy-failed-detail = That action failed: { $reason }. The quota numbers above are unchanged.
# §J B1 — the two workspace-register remediation actions on the over-quota
# card. remedy-hint names the store because the card reads as tenant-wide while
# both actions are bound to one store; the copy must not imply otherwise.
settings-license-quota-remedy-aria = Workspace register remediation
settings-license-quota-remedy-title = Workspace registers
settings-license-quota-remedy-hint = Suspend the surplus registers of { $store }, or restore the ones an earlier downgrade suspended. Only this store is affected.
settings-license-quota-remedy-suspend = Suspend surplus
settings-license-quota-remedy-recover = Restore suspended
settings-license-quota-remedy-suspended = { $count } surplus register(s) suspended. They are disabled, not deleted.
settings-license-quota-remedy-recovered = { $count } suspended register(s) restored.
settings-license-quota-remedy-none = Nothing to change — no register of this store is over the limit or suspended.

### First-run provisioning (ADR #56 §2.3). The flow asks three things and then
### provisions; the nine-step wizard's later stages became in-app settings on
### an already-working terminal.
setup-provision-title = Set up this terminal
setup-provision-account-section = kasir.mu Account
setup-provision-account-hint = Connect your device to your free account to enable automatic sync and license protection.
setup-provision-offline-warn = Internet connection is required to create or link your account.
# The way OUT of the offline state, not just the reason the way IN is shut.
# provision_device is local SQLite, so a merchant with no signal can still set
# the terminal up — but on the linked (default) mode every control is disabled
# and the warning said only why. This is the one click that reaches the mode that
# still works.
setup-provision-offline-switch-local = Set up without an account instead
# What QR pairing actually costs, stated before the merchant taps it: a second
# device ALREADY signed in to the account. It reads as universal otherwise, and a
# merchant setting up a single terminal alone cannot meet it.
# Plain text, NOT `{ ' …' }`. A message whose whole value is a bare placeable is
# rejected by the Fluent parser, so the id resolves to nothing at runtime and
# @fluent/react falls back to the component's children — which is English on
# every device. Caught on hardware 2026-10-01, not by any test: the id appeared
# in both bundles and in the built asset, and the only symptom was a console
# warning. `verify-bundle-parity` counts KEYS, so it saw a key present and passed.
# The leading space that motivated the placeable is handled in JSX instead.
setup-account-pair-requirement = QR pairing needs a second phone signed in to your account.
# The submit gate, named. A disabled button cannot be pressed and cannot explain
# itself, and this card is taller than the viewport, so the unmet requirement and
# the control that fixes it were both invisible. Items are buttons: each moves
# focus to the field that must change.
setup-provision-gate-heading = Still needed before you can finish setup:
setup-provision-gate-account = Link an account, or pick "Offline only"
setup-provision-gate-store-type = Choose the kind of shop
setup-provision-gate-location = Shop name
setup-provision-gate-owner-name = Your name
setup-provision-gate-username = Login name
setup-provision-gate-pin = A PIN of at least 4 digits
setup-provision-gate-pin-match = Both PINs the same
# What the terminal is being provisioned WITH. provisionDevice has always sent
# currency and timezone; the merchant was told neither.
setup-provision-locale-note = Set up in { $currency } ({ $timezone }). You can change this later in Settings.
# Step labels for the first-run progress rail. Three steps, matching the three
# decisions the form actually gates submission on: how the terminal is linked,
# what kind of shop it is, and who signs in. A rail is not decoration here — the
# card is ~1420px tall on a 1366px tablet, so the submit button starts below the
# fold and the merchant cannot see where they are without one.
setup-provision-mode-section = Does this terminal link to your account?
setup-provision-step-progress = Step { $current } of { $total }
setup-provision-step-account = Account
setup-provision-step-store = Shop
setup-provision-step-owner = Owner
setup-provision-step-back = Back
setup-provision-step-next = Next
setup-mode-local-title = Offline only
setup-mode-local-desc = Keep this terminal completely offline. No account, no cloud sync — a free starter workspace is created on the device.
setup-mode-linked-title = Link your kasir.mu account
setup-mode-linked-desc = Sign up or sign in to attach this terminal to your account, for multi-device sync, cloud backup, and your plan.
setup-tab-pair = QR Pairing
setup-tab-google = Google Sign-in
setup-tab-email = Email Code
setup-provision-store-type = What kind of shop is this?
setup-store-type-simple-retail = Shop
setup-store-type-simple-retail-blurb = Barcode, cash, receipt, inventory, tax
setup-store-type-restaurant = Restaurant or cafe
setup-store-type-restaurant-blurb = Tables, kitchen display, staff login
setup-provision-tax-preset = Tax Preset
setup-tax-preset-ppn11 = PPN 11%
setup-tax-preset-ppn11-desc = Indonesian VAT standard (11%)
setup-tax-preset-ppn11-service5 = PPN 11% + Service 5%
setup-tax-preset-ppn11-service5-desc = Restaurant & cafe with service charge
setup-tax-preset-tax-free = Tax-free (0%)
setup-tax-preset-tax-free-desc = Non-taxable enterprise
setup-provision-seed-catalog = Seed 5 sample products to get started
setup-provision-location-label = Shop name
setup-provision-owner-name-label = Your name
setup-provision-owner-username-label = Login name
setup-provision-pin-label = PIN (at least 4 digits)
setup-provision-pin-confirm-label = Confirm PIN
setup-provision-pin-too-short = Use at least 4 digits.
setup-provision-pin-mismatch = These PINs do not match yet.
setup-provision-submit = Finish setup
setup-provision-success = This terminal is ready.
setup-provision-error = Could not finish setting up this terminal. Please try again.
setup-provision-account-required = Please link your kasir.mu account before finishing setup.

# `setup-account-title` and `setup-account-desc` were removed 2026-10-01: they
# belonged to the RETIRED SetupWizard account step (deleted in badd31d2e) and no
# source referenced either — see setup-wizard-audit.md recommendation 2. The
# account family below is ProvisioningFlow's, and its heading is its own.
setup-account-google = Continue with Google
setup-account-waiting = Waiting for your browser…
setup-account-linked = Linked to { $email }.
setup-account-failed = Could not link this device. You can try again, or continue without linking.
setup-account-retry = Try again
setup-account-tablet = Use the code sent to your account email to link this device.
setup-account-email = Account email
# Visible labels for the tablet's email/code fields. They shipped with only a
# `placeholder`, which is not an accessible name: a screen reader announced two
# unlabelled text boxes, and the only way to address them by name was the
# placeholder — which the browser erases the moment the user types.
setup-account-email-label = Account email
setup-account-code-label = Verification code
setup-account-send = Email me a code
setup-account-code = 6-digit code
setup-account-verify = Verify
# `setup-account-sent` and `setup-account-optional` removed 2026-10-01, same as
# the pair above: both were the retired wizard's, and both were unread — the flow
# says nothing when the code is sent (the code field appearing IS the signal).
# The tablet's in-flight states. `setup-account-waiting` above names a browser and stays with
# the Google control, which really does open one.
setup-account-sending = Sending the code…
setup-account-verifying = Checking the code…
# Inline failures for the tablet's email leg. `setup-account-failed` above is the
# "could not link" sentence and reads wrong for a code that was merely rejected:
# nothing was linked yet, and the fix is to retype the code, not to try the whole
# account connection again. Each names the step that actually failed.
setup-account-send-failed = Could not send the code. Check the address and try again.
setup-account-verify-failed = That code did not work. Check it and try again, or resend.

# Accessible name for a feature toggle row. The code used to write
# `Toggle ${f.label}`, which concatenated the English word "Toggle" with the
# *unlocalized* array entry, so a screen reader announced "Toggle Inventory
# Tracking" to an Indonesian user even though the visible label was correct.

setup-features-toggle-aria =
    .aria-label = Toggle { $label }

# QRIS setup gate (C1 Free→Plus trigger — onboarding)

# Feature names (short — for review tags)

# Feature full labels (for toggle rows)

# Feature descriptions

    [one] feature enabled
    *[other] features enabled
}

# Live Setup Preview
lsp-title = Feature Preview
lsp-subtitle =
  The sidebar will show { $count } route(s) enabled by your selection
lsp-section-workspaces = Workspaces
lsp-section-nav = Navigation Items
lsp-workspaces-aria = Workspace preview
lsp-nav-aria = Navigation preview
lsp-nav-empty = No navigation items unlocked
lsp-nav-count = { $count } / { $total } items unlocked
lsp-ws-status-active = { $name } — active
lsp-ws-status-inactive = { $name } — inactive

ws-preview-name-restaurant-pos = Restaurant POS
ws-preview-name-store-pos = Store POS
ws-preview-name-kds = Kitchen Display
ws-preview-name-warehouse = Warehouse
ws-preview-name-admin = Admin

# Settings Page
settings-title = Settings
settings-page-title = Settings

# ── Sidebar navigation labels ──
settings-nav-general = General
settings-nav-sync = Cloud Sync
settings-nav-license = License
settings-nav-topology = Topology

# ── Settings screens scaffold (rebuild) ──
# One nav label per blank screen under features/settings/screens/. The General
# scaffold reuses settings-nav-general above; the twelve below pair one-to-one
# with the remaining files, in their own order.
settings-nav-license-subscription = License & Subscription
settings-nav-devices-connectivity = Devices & Connectivity
settings-nav-business-defaults = Business Defaults
settings-nav-features-modules = Features & Modules
settings-nav-security-account = Security & Account
# Heading of the Security & Account page's single card: the signed-in user, their
# role, and the sign-out control (rendered by components/RoleBadge.tsx).
settings-section-security = Active session
settings-nav-data-sync = Data & Sync
settings-nav-data-management = Data Management
settings-nav-sync-status = Sync Status
settings-nav-sync-conflicts = Sync Conflicts
settings-nav-offline-queue = Offline Queue
settings-nav-tax-configuration = Tax Configuration
settings-nav-exchange-rates = Exchange Rates
settings-nav-system-diagnostics = System Diagnostics
# Settings hub nav label for the report-scheduling screen. Desktop-only surface:
# the four email commands are registered by apps/desktop-tauri alone.
settings-nav-email-reports = Email Reports
# Restored in round 158 with the screen: the 15-key rebuild removed this key when it
# dropped the appearance section, and the section is back.
settings-nav-appearance = Appearance
settings-email-desktop-only = Sending and scheduling reports needs the desktop app.
settings-screen-placeholder = This page is being rebuilt.
settings-screen-migrating = Existing settings content will move here selectively.
# The settings page floor gate: roleAtLeast (utils/role.ts) shows this copy to any
# role below the admin floor.
# (The old `settings-nav-plus-badge-aria` key lived here. It was retired when the
# sidebar's hardcoded "Plus+" text pill became a tier-driven TIER_BADGE SVG:
# the badge now states the plan through `workspace-home-tools-requires-tier-<tier>`
# in shared.ftl, the same key the home Tools cards use, so the two surfaces
# cannot word the requirement differently.)
settings-locked-title = Settings restricted
settings-locked-desc = Settings are available to managers, administrators, and owners only.
settings-sidebar-nav-aria = Settings navigation
settings-sidebar-expand-aria = Expand settings sidebar
settings-sidebar-collapse-aria = Collapse settings sidebar
settings-back-aria = Go back
settings-sidebar-search-aria = Search settings
settings-sidebar-search-clear-aria = Clear search
# Survives the flat IA: with no categories left, "collapse all" folds every
# page into the icon rail, i.e. collapses the sidebar.
settings-sidebar-collapse-all-aria = Collapse all pages
settings-search-placeholder = Search
settings-shortcut-btn-aria = Keyboard shortcuts
settings-shortcuts-title = Keyboard shortcuts
settings-sidebar-pinned-group-aria = Pinned sections
settings-sidebar-resize-aria = Resize sidebar
settings-nav-pin-aria = Pin { $name }
settings-nav-unpin-aria = Unpin { $name }
settings-sidebar-no-results = No matching sections
settings-sidebar-clear-results = Clear search

# ── Live-region announcements (localized via Fluent vars, P60-4e) ──
settings-announce-section-opened = { $section } settings opened
settings-announce-search-none = No settings match your search
settings-announce-search-count =
    { $count ->
        [one] { $count } result found
       *[other] { $count } results found
    }
settings-announce-search-cleared = Search cleared

settings-key-rotation-overdue = Encryption key rotation is overdue. Please rotate keys from Security settings to maintain PCI-DSS compliance.
settings-key-rotation-due =
    { $count ->
        [one] Encryption key rotation due in { $count } day. Please rotate from Security settings.
       *[other] Encryption key rotation due in { $count } days. Please rotate from Security settings.
    }

# ── Keyboard shortcut descriptions (popover) ──
settings-shortcuts-desc-navigate = Navigate items
settings-shortcuts-desc-firstlast = First / last item
settings-shortcuts-desc-close = Close mobile sidebar

settings-theme-toggle-dark-aria = Switch to dark mode
settings-theme-toggle-light-aria = Switch to light mode
settings-loading = Loading settings…
settings-section-loading = Loading…
settings-load-partial = Some settings could not be loaded. Try again.
settings-section-store = Store
settings-section-currency = Currency
settings-currency-loading = Loading currencies…
settings-field-store-name = Store name
# Shown under the store-name input when it is left empty on blur. Mirrors the
# `required` attribute the input already carries.
settings-store-name-required = Store name is required
settings-field-address = Address
settings-field-branch = Branch
settings-field-tax-id = Tax / VAT ID
settings-field-default-currency = Default currency

# ── Display sub-section fields ──
settings-btn-save = Save
settings-close-unsaved-title = Leave with unsaved changes?
settings-close-unsaved-msg = Your settings changes have not been saved. Closing now discards them.
settings-close-unsaved-discard = Discard & close
settings-close-unsaved-keep = Keep editing
settings-btn-revert = Revert

settings-btn-revert-aria =
    .aria-label = Revert settings to last saved state

settings-saved = Saved!
settings-section-sync = Cloud Sync
settings-sync-server-url = Server URL
settings-sync-resolved-origin = Server in use: { $origin } ({ $source })
settings-sync-api-key = API Key
settings-sync-enabled = Enable Cloud Sync
settings-sync-sync-now = Sync Now
settings-sync-syncing = Syncing…
settings-sync-test-connection = Test Connection
settings-sync-testing = Testing…
settings-sync-test-failed = Connection test failed
settings-sync-token-request-failed = Token request failed — check server URL
settings-sync-request-token = Request Token
settings-sync-requesting = Requesting…
settings-sync-error = Sync failed
settings-sync-plan-required = Cloud sync requires a paid plan
settings-sync-plan-required-hint = Your local sales keep working — upgrade to sync them to the cloud.

# ── Token expiry badge ──────────────────────────────────
settings-sync-expiry-expired = Expired
settings-sync-expiry-in-days = { $count ->
    [one] Expires in 1 day
   *[other] Expires in { $count } days
}
settings-sync-expiry-in-hours = { $count ->
    [one] Expires in 1 hour
   *[other] Expires in { $count } hours
}
settings-sync-expiry-in-minutes = { $count ->
    [one] Expires in 1 minute
   *[other] Expires in { $count } minutes
}
settings-sync-expiry-less-than-minute = Expires in less than a minute
settings-sync-expiry-fallback = Expires { $iso }
settings-sync-result = Last sync: { $synced } synced, { $failed } failed
settings-sync-success = Sync complete: { $synced } synced, { $failed } failed
settings-sync-nothing = Nothing to sync — all caught up
settings-store-name-placeholder =
    .placeholder = kasir.mu Store
settings-address-placeholder =
    .placeholder = 123 Main Street
settings-tax-id-placeholder =
    .placeholder = 12-3456789
settings-branch-placeholder =
    .placeholder = Main Branch
settings-server-url-placeholder =
    .placeholder = https://api.example.com
settings-api-key-placeholder =
    .placeholder = Enter API key
settings-api-key-masked =
    .placeholder = ••••••••
settings-api-key-show-aria = Show API key
settings-api-key-hide-aria = Hide API key
settings-btn-save-aria =
    .aria-label = { $state ->
        [saved] Saved!
       *[save] Save settings
    }
settings-save-error = Failed to save settings. Please try again.
settings-save-partial = Some settings could not be saved. Try again.
settings-load-failed = Failed to load settings
settings-retry = Retry
settings-sync-not-configured = Sync is not configured. Enter a server URL and enable sync.
# Status-bar sync pill: the device has NO server URL at all — a configuration
# gap, not an outage. Deliberately not "Offline" (statusbar-offline-msg).
statusbar-sync-unconfigured-msg = { $name } · Not configured
# Status-bar sync pill: URL and credential ARE stored, but the server refused
# the credential. Distinct from both neighbours on purpose — not "Not
# configured" (there IS a configuration) and not "Offline" (the server
# answered). The fix is re-linking the terminal, not the network.
statusbar-sync-unauthorized-msg = { $name } · Credential rejected
settings-sync-status-idle = Ready
settings-sync-status-ok = Connected
settings-sync-pending-count = { $count } pending
settings-sync-summary-pending = pending
settings-sync-summary-synced = synced
settings-sync-summary-failed = failed
settings-sync-summary-conflicts = conflicts
settings-sync-plan-label = Plan
settings-sync-plan-free = Free
settings-sync-plan-pro = Pro
settings-sync-plan-upgrade-hint = Upgrade to sync to the cloud
settings-sync-last-synced = Last synced { $time }
settings-sync-last-synced-never = Never synced
settings-sync-oldest-pending = Oldest pending { $time }
settings-sync-oldest-pending-none = Queue empty
settings-sync-time-just-now = just now
settings-sync-time-minutes-ago = { $count }m ago
settings-sync-time-hours-ago = { $count }h ago
settings-sync-time-days-ago = { $count }d ago
settings-sync-pull = Pull from Server
settings-sync-pulling = Pulling…
settings-sync-pull-empty = Server returned empty snapshot — nothing to pull
settings-sync-pull-result = Last pull: { $products } products, { $tax_rates } tax rates, { $users } users

# ── System & License ──
settings-app-version = kasir.mu Enterprise v{ $version }

# ── License Info Section ──
settings-section-license = License
settings-license-tier = Tier
settings-license-status-label = Status
settings-license-expires = Expires
settings-license-grace = Grace Period Until
settings-license-max-stores = Max Stores
settings-license-max-pos = Max POS Instances
settings-license-tenant-id = Tenant ID
settings-license-allowed-types = Allowed Workspace Types
settings-license-allowed-types-all = All
settings-license-not-activated = No license activated. Activate a license to see details here.
settings-license-activate = Activate in the web dashboard
settings-license-server-tier = Server Tier
settings-license-server-active = Server Active
settings-license-server-expires = Server Expires
settings-license-server-results = License Check Results
settings-license-unlimited = Unlimited
settings-license-yes = Yes
settings-license-no = No
settings-license-status-active = Active
settings-license-tier-free = Free
settings-license-tier-pro = Pro
settings-license-tier-premium = Premium
settings-license-tier-enterprise = Enterprise
settings-license-ws-retail = Retail
settings-license-ws-restaurant = Restaurant
settings-license-ws-cafe = Café
settings-license-ws-kiosk = Kiosk
settings-license-ws-franchise = Franchise
settings-license-ws-warehouse = Warehouse
settings-license-server-status-retrieved = Server license status retrieved.
settings-license-server-check-failed = Server check failed
settings-license-server-status = Server Status
settings-license-live-online = Live
settings-license-live-offline = Offline
settings-license-live-inactive = Inactive
settings-license-live-checking = Checking…
settings-license-last-checked = Last checked: { $when }
settings-license-just-now = just now
settings-license-seconds-ago = { $seconds }s ago
settings-license-minutes-ago = { $minutes }m ago
settings-license-refresh = Refresh
settings-license-refresh-aria = Refresh license status
settings-license-poll-offline = Server unreachable
settings-license-load-failed = Failed to load license info
# C3.3: Pause/resume subscription
settings-license-subscription-actions = Subscription
settings-license-pause-subscription = Pause subscription
settings-license-pause-aria = Pause subscription for 1 month
settings-license-pause-success = Subscription paused. Resume anytime.
settings-license-pause-failed = Failed to pause subscription
settings-license-paused-until = Paused until
settings-license-resume-subscription = Resume subscription
settings-license-resume-aria = Resume paused subscription
settings-license-resume-success = Subscription resumed!
settings-license-resume-failed = Failed to resume subscription
# ADR #58 §2.3: Pre-expiry re-authentication window
settings-license-reauth-banner-title = Subscription Renewal Check Required
settings-license-reauth-banner-desc = Your subscription expires in { $days } days. Connect to the internet to re-authenticate with the license server.
settings-license-reauth-action = Verify Online Now

# Appearance / Brand settings
appearance-primary-colour = Primary Colour
appearance-primary-colour-picker-aria =
    .aria-label = Primary colour picker
appearance-colour-hex-aria =
    .aria-label = Colour hex value
appearance-reset-colour-aria =
    .aria-label = Reset colour to default
appearance-reset-colour = Reset to default
appearance-follow-theme-aria = Following theme colour
    .aria-label = Following theme colour — pick a colour to override
appearance-follow-theme = Following theme colour
appearance-logo = Store Logo
appearance-logo-alt =
    .alt = Store logo
appearance-choose-logo = Choose Logo
appearance-choose-logo-aria =
    .aria-label = Pick logo file
appearance-store-name = Display Store Name
appearance-interface-zoom = Interface Zoom
appearance-zoom-auto = Automatic (Scale with screen)
appearance-zoom-100 = 100% (Default)
appearance-zoom-125 = 125%
appearance-zoom-150 = 150%
appearance-zoom-200 = 200%
appearance-branding = Branding
appearance-interface = Interface
appearance-preview-heading = Preview
appearance-store-name-fallback = kasir.mu
appearance-hw-accel = Hardware Acceleration
appearance-hw-accel-aria =
    .aria-label = Toggle hardware acceleration
appearance-hw-accel-hint = Disable if UI animations feel janky on low-end devices. Restart the app for the change to take full effect.
appearance-preview = Preview
appearance-preview-btn-label = Primary Button
appearance-preview-btn-outline-label = Secondary
appearance-preview-badge-label = Live
appearance-reset-all-aria =
    .aria-label = Reset all to defaults
appearance-reset-all = Reset all to defaults
appearance-reset-all-confirm-title = Reset Appearance
appearance-reset-all-confirm = Reset all appearance settings to their defaults? This cannot be undone.
appearance-reset-all-success = Appearance settings reset to defaults
appearance-reset-all-failed = Failed to reset appearance settings
appearance-save-aria =
    .aria-label = Save appearance
appearance-save-success = Appearance settings saved
# The logo picker opens a native file dialog, which only the desktop shell has.
# The colour and store-name controls beside it work on both shells.
settings-appearance-logo-desktop-only = Choosing a logo needs the desktop app. Colours and the store name can still be changed here.
appearance-save-failed = Failed to save appearance settings

# Settings option labels

# Category Management
category-delete-aria =
    .aria-label = Delete category { $name }
category-delete-dialog-aria = Delete category
category-colour-picker-aria = Pick a colour
category-colour-swatch-aria =
    .aria-label = Select colour { $colour }
category-name-fallback = Category Name

# Data Management Screen
data-mgmt-title = Data Management
data-mgmt-tabs-aria = Data management actions
data-mgmt-tab-export = Export
data-mgmt-tab-import = Import
data-mgmt-tab-backup = Backup
data-mgmt-tab-restore = Restore

# Export wizard
data-mgmt-export-wizard-aria = Export wizard
data-mgmt-export-title = Select data to export
data-mgmt-export-types-aria = Data types to export
data-mgmt-export-select-all = Select all / none
data-mgmt-type-products = Products
data-mgmt-type-products-desc = SKU, name, price, barcode, stock
data-mgmt-type-categories = Categories
data-mgmt-type-categories-desc = Category id, name, colour
data-mgmt-type-sales = Sales
data-mgmt-type-sales-desc = Sale header, line items, payments
data-mgmt-type-customers = Customers
data-mgmt-type-customers-desc = Name, email, phone, loyalty points
data-mgmt-type-users = Users
data-mgmt-type-users-desc = Usernames, display names, roles (no passwords)
data-mgmt-type-settings = Settings
data-mgmt-type-settings-desc = Store config, receipts, feature flags
data-mgmt-export-date-from = From
data-mgmt-export-date-to = To
data-mgmt-export-next = Next: Encryption
data-mgmt-export-exporting = Exporting…
data-mgmt-export-complete = Export complete
data-mgmt-export-done-text = Data exported to:
data-mgmt-export-selected-types = Selected types:
data-mgmt-export-new-export = New export

# Encryption step
data-mgmt-encrypt-title = Set encryption password
data-mgmt-encrypt-desc = The export file will be encrypted with AES-256-GCM. Choose a strong password — you will need it to import the data later.
data-mgmt-encrypt-password = Password
data-mgmt-encrypt-password-placeholder = At least 8 characters
data-mgmt-encrypt-confirm = Confirm password
data-mgmt-encrypt-confirm-placeholder = Re-enter password
data-mgmt-encrypt-back = Back
data-mgmt-encrypt-export = Export

# Import wizard
data-mgmt-import-wizard-aria = Import wizard
data-mgmt-import-title = Select a backup file
data-mgmt-import-desc = Choose an encrypted .kasirpkg file to import. The file must have been created by kasir.mu export.
data-mgmt-import-browse = Browse files…
data-mgmt-import-preview-title = Preview import
data-mgmt-import-meta-file = File
data-mgmt-import-meta-store = Store
data-mgmt-import-meta-version = Version
data-mgmt-import-meta-created = Created
data-mgmt-import-meta-contains = Contains
# M10b — a v1 .kasirpkg's plaintext header was never signed, so the four fields
# ABOVE this warning can have been rewritten before the preview opened the file.
# A warning, never a block: old packages are legitimate, and the payload's
# AES-GCM tag is still checked by import_data.
data-mgmt-import-header-unauthenticated-title = Legacy package format — header not authenticated
data-mgmt-import-header-unauthenticated-desc = This file was created before package headers were signed. Its store name, app version, creation time and data types are readable, but they are not authenticated and tampering with them cannot be detected. Import is still allowed; treat the details above as unverified.
data-mgmt-import-password = Decryption password
data-mgmt-import-password-placeholder = Enter the export password
data-mgmt-import-cancel = Cancel
data-mgmt-analyse-file = Analyse file
data-mgmt-import-start = Start import
data-mgmt-import-confirm-title = Import Data
data-mgmt-import-confirm-message = Importing will overwrite current data with the contents of the backup file. This cannot be undone. Do you want to proceed?
data-mgmt-import-dry-run-complete = Importing…
data-mgmt-import-dry-run-title = What this package carries
data-mgmt-import-package-rows = { $count } rows in this package.
data-mgmt-import-overwrite-note = Products, categories, customers, users and settings from the package replace the ones already here — a product with the same SKU takes the package's price and cost. Sales already in this store are left untouched.
data-mgmt-import-complete = Import complete
data-mgmt-import-done-text = All data has been imported successfully.
data-mgmt-import-done-written = { $count } rows written.
data-mgmt-import-done-sales-skipped = { $count } sale(s) were already in this store and were left untouched.
data-mgmt-import-new-import = New import

# Backup section
data-mgmt-backup-status-aria = Backup status
data-mgmt-backup-title = Database backup
data-mgmt-backup-desc = Create an online snapshot of the current database. The backup runs in the background and does not interrupt POS operations.
data-mgmt-backup-label-last = Last backup
data-mgmt-backup-never = Never
data-mgmt-backup-label-size = Size
data-mgmt-backup-create = Create backup now
data-mgmt-backup-backing-up = Backing up…

# Restore section (C8 S5b)
#
# The restore is a SAFE-MODE operation (D5): the request is recorded here and
# performed on the next start, before anything opens the database. No string
# here may promise an immediate restore, and none does.
data-mgmt-restore-status-aria = Restore status
data-mgmt-restore-title = Restore from backup
data-mgmt-restore-desc = Replace the live database with one of the backup generations stored beside it. The restore runs the next time kasir.mu starts, before anything opens the database.
data-mgmt-restore-loading = Reading backup generations…
data-mgmt-restore-empty = No backup generations were found beside the database.
data-mgmt-restore-generation = Generation { $number }
data-mgmt-restore-label-size = Size
data-mgmt-restore-label-modified = Modified
data-mgmt-restore-label-schema = Backup schema
data-mgmt-restore-schema-unknown = Unknown
data-mgmt-restore-verdict-acceptable = Usable
data-mgmt-restore-verdict-older = Usable, older schema
data-mgmt-restore-verdict-newer = Refused, newer schema
data-mgmt-restore-verdict-corrupt = Refused, corrupt
data-mgmt-restore-request = Restore this backup
data-mgmt-restore-confirm-title = Restore from this backup?
data-mgmt-restore-confirm-desc = To confirm, type the store name that this BACKUP carries — not the name of the store you are running now. The name is not shown anywhere, on purpose: typing it is the confirmation that you have the right backup.
data-mgmt-restore-store-name-label = Store name in the backup
data-mgmt-restore-store-name-placeholder = Type the backup's store name
data-mgmt-restore-submit = Request restore
data-mgmt-restore-cancel = Cancel
data-mgmt-restore-next-boot = This restore will run the next time kasir.mu starts. You can keep using the app until then.
data-mgmt-restore-pending-aria = A restore is already pending
data-mgmt-restore-pending-title = A restore is already pending
data-mgmt-restore-pending-desc = A restore has been requested and will run the next time kasir.mu starts. Requesting another would replace it.
data-mgmt-restore-pending-requested = Requested
data-mgmt-restore-pending-unreadable = The pending request could not be read
data-mgmt-restore-cli-hint = You can also restore from the command line: run the kasir.mu CLI restore command while the app is closed.
# Shown on the TABLET, where the CLI hint above is unusable: kasirmu-cli is not a
# dependency of apps/mobile-tauri, so the device cannot run a restore command.
data-mgmt-restore-tablet-unavailable = Restoring a backup is not available on the tablet. Open the store database from a desktop install of kasir.mu to restore one.

# Toast notifications
data-mgmt-toast-restore-success = Restore requested. It will run the next time kasir.mu starts.
data-mgmt-toast-restore-fail = Could not request the restore
data-mgmt-toast-restore-store-mismatch = That store name does not match the backup
# Any OTHER refusal: a corrupt candidate, no room on disk, a path outside the store,
# a lost permission. It must not blame the typed name, which only one refusal is about.
data-mgmt-toast-restore-refused = The restore request was refused, so nothing will be restored
data-mgmt-toast-backup-success = Backup created successfully
data-mgmt-export-complete-aria = Export complete
data-mgmt-import-complete-aria = Import complete
data-mgmt-toast-backup-fail = Backup failed
data-mgmt-toast-export-select-type = Select at least one data type to export
data-mgmt-toast-export-password-length = Password must be at least 8 characters
data-mgmt-toast-export-password-match = Passwords do not match
data-mgmt-toast-export-success = Export complete
data-mgmt-toast-export-fail = Export failed
data-mgmt-toast-import-enter-password = Enter the export password
data-mgmt-toast-import-no-file = No file selected
data-mgmt-toast-import-success = Import complete
data-mgmt-toast-import-fail = Import failed
data-mgmt-toast-file-picker-fail = Failed to open file picker
data-mgmt-toast-backup-status-fail = Failed to load backup status

# Aria labels

# Feature Toggles
feature-toggle-title = Feature Toggles
feature-toggle-subtitle = { $enabled } / { $total } enabled
feature-toggle-group-core = Core
feature-toggle-group-payments = Payments
feature-toggle-group-products = Products
feature-toggle-group-staff = Staff
feature-toggle-group-hardware = Hardware
feature-toggle-group-business-rules = Business Rules
feature-toggle-group-restaurant = Restaurant
feature-toggle-group-scaling = Scaling
feature-toggle-group-reporting = Reporting
feature-toggle-group-advanced = Advanced
feature-toggle-error-load = Failed to load features
feature-toggle-error-toggle = Failed to toggle feature
feature-toggle-enabled = Feature enabled
feature-toggle-disabled = Feature disabled
feature-toggle-auto-enabled = Auto-enabled dependencies: { $list }
feature-toggle-retry = Retry
feature-toggle-empty = No features found.
feature-toggle-empty-search = No features match your search.
feature-toggle-search-placeholder =
    .placeholder = Search features…
feature-toggle-search-aria = Search features
feature-toggle-search-clear-aria = Clear search
feature-toggle-bulk-enable = Enable All
feature-toggle-bulk-disable = Disable All
feature-toggle-bulk-enable-aria = Enable all { $group } features
feature-toggle-bulk-disable-aria = Disable all { $group } features
feature-toggle-bulk-enabled = All { $group } features enabled
feature-toggle-bulk-disabled = All { $group } features disabled
feature-toggle-requires = Requires: { $deps }
feature-toggle-group-aria = { $group } features
feature-toggle-toggle-aria = Toggle { $name }

# ── Data Management ──
data-mgmt-password-show-aria = Show password
data-mgmt-password-hide-aria = Hide password

# ── Settings screen ──

# Settings receipt preview

# Settings decimal separator options

# Settings paper width options

# Payments tab

# Tender presets

# Sound & language

# Quick links

# Customer-facing display

# New tab labels

# Section headings (when a sub-screen doesn't render its own)

# Sync tab
settings-sync-token-hint = Stored securely in the database — never in localStorage
settings-sync-last = Last sync
settings-sync-pending = Pending changes
settings-sync-confirm-overwrite = Overwrite local data with the server snapshot?
settings-sync-confirm-pull-title = Pull from server?
settings-sync-pull-toast-success = Pulled { $products } products, { $tax_rates } tax rates, { $users } users from server
settings-field-language = Language

# ── Field validation ──
settings-tax-id-pattern-hint = Letters, numbers, dashes, dots, and slashes only, max 20 characters

# ── Updates ──

# ── Email Report Settings ──
settings-section-email = Email Reports
settings-email-description = Configure SMTP to receive scheduled report emails.
settings-email-host = SMTP Host
settings-email-host-placeholder = smtp.example.com
settings-email-port = Port
settings-email-username = Username
settings-email-username-placeholder = Optional
settings-email-password = Password
settings-email-password-placeholder =
    .placeholder = Enter password
settings-email-password-show = Show password
settings-email-password-hide = Hide password
settings-email-from = From Address
settings-email-from-placeholder = reports@mystore.com
settings-email-use-tls = Use STARTTLS
settings-email-save-btn = Save SMTP Settings
settings-email-saved-btn = Saved ✓
settings-email-loading = Loading email settings…
settings-email-saved = SMTP settings saved
settings-email-save-error = Failed to save SMTP settings
settings-email-host-required = SMTP host is required
settings-email-from-required = A valid from-address is required
settings-email-test-btn = Send Test Report
settings-email-sending = Sending…
settings-email-test-tooltip = Sends a test report to the first configured recipient

# ── Email Report Schedule ──
settings-section-schedule = Report Schedule
settings-schedule-loading = Loading schedule…
settings-schedule-description = Configure how often scheduled report emails are sent.
settings-schedule-enabled = Enable Scheduled Reports
settings-schedule-cadence = Frequency
settings-schedule-cadence-daily = Daily
settings-schedule-cadence-weekly = Weekly (Monday)
settings-schedule-cadence-monthly = Monthly (1st)
settings-schedule-time = Send Time
settings-schedule-timezone = Timezone
settings-schedule-timezone-placeholder = UTC
settings-schedule-lookback = Lookback Days
settings-schedule-report-types = Report Types
settings-schedule-recipients = Recipients
settings-schedule-add-recipient = + Add Recipient
settings-schedule-save-btn = Save Schedule
settings-email-schedule-saved = Report schedule saved

# ── Report type labels for schedule ──
settings-schedule-report-type-daily-revenue = Daily Revenue
settings-schedule-report-type-weekly-revenue = Weekly Revenue
settings-schedule-report-type-monthly-revenue = Monthly Revenue
settings-schedule-report-type-top-products = Top Products
settings-schedule-report-type-hourly-heatmap = Hourly Heatmap
settings-schedule-report-type-category-breakdown = Category Breakdown
settings-schedule-report-type-low-stock-alerts = Low Stock Alerts

# ── Schedule recipient aria labels ──
settings-schedule-recipient-aria = Recipient { $number }
settings-schedule-recipient-remove-aria = Remove recipient { $number }
settings-schedule-recipient-add-aria = Add recipient

# ── Email test/schedule error fallbacks ──
settings-email-test-send-failed = Failed to send test email
settings-email-schedule-save-failed = Failed to save schedule

# ── Workspace Cards (ADR #22 Phase 1) ──
workspace-pos-receipt-heading = Receipt Settings
workspace-pos-paper-width = Paper Width
workspace-pos-show-currency = Show Currency
workspace-pos-show-tax = Show Tax
workspace-pos-tax-rounding = Tax Rounding
workspace-pos-tax-rounding-halfup = Round Half Up
workspace-pos-tax-rounding-truncate = Truncate (Legacy)
workspace-pos-show-table = Show Table Number
workspace-pos-footer = Receipt Footer
workspace-pos-printer-heading = Printer
workspace-pos-printer-connection = Connection
workspace-pos-printer-ip = IP Address
workspace-pos-printer-bluetooth = Bluetooth Address (MAC)
workspace-pos-printer-paper-size = Paper Size
workspace-pos-hardware-actions = Hardware Actions
workspace-pos-test-print = Test Print
workspace-pos-test-drawer = Test Cash Drawer
workspace-pos-scanner-heading = Barcode Scanner
workspace-pos-scanner-mode = Input Mode
workspace-pos-scanner-device = Device ID
workspace-resto-table-heading = Table Management
workspace-resto-table-enable = Enable Table Layout
workspace-resto-table-hint = Tables appear on the POS screen for dine-in orders
workspace-resto-courses-heading = Course Firing
workspace-resto-courses-enable = Enable Course Firing
workspace-resto-courses-hint = Send appetizers, mains, and desserts to the kitchen in sequence
workspace-resto-kitchen-printer-heading = Kitchen Printer
workspace-resto-kp-connection = Connection
workspace-resto-kp-disabled = Disabled
workspace-resto-kp-ip = Kitchen Printer IP
workspace-kds-sla-heading = SLA Escalation
workspace-kds-sound = New Order Sound
workspace-kds-yellow-threshold = Yellow Alert (min)
workspace-kds-red-threshold = Red Alert (min)
workspace-kds-display-heading = Ticket Display
workspace-kds-auto-ack = Auto-Accept
workspace-kds-density = Density
workspace-inv-threshold-heading = Stock Thresholds
workspace-inv-low-stock = Low Stock Alert At
workspace-inv-units = { $count } items
workspace-inv-threshold-hint = Alert when stock falls below this quantity
workspace-inv-deduction-heading = Deduction Rules
workspace-inv-deduction-warehouse = Prefer Warehouse First
workspace-inv-deduction-hint = When enabled, stock is deducted from warehouse before store shelves
workspace-terminal-prefs-heading = Terminal Preferences
workspace-terminal-sound = Sound Volume
workspace-terminal-dark-mode = Dark Mode
workspace-terminal-scale-zero = Auto-Zero Scale on Boot

# ── Store Info Card (ADR #22 Phase 2) ──
workspace-store-info-heading = Store Info
workspace-store-info-name = Name
workspace-store-info-address = Address
workspace-store-info-branch = Branch
workspace-store-info-currency = Currency
workspace-store-info-tax-id = Tax ID

# ── Topology Editor (ADR #22 Phase 2) ──
workspace-type-selector-label = Workspace Type

# ── Phase 3 workspace nav items ──

# ── Workspace Settings Modal (ADR #22 Phase 4) ──
workspace-modal-title = Workspace Settings
workspace-modal-admin-settings = Admin Settings ↗
workspace-modal-close-aria = Close settings
workspace-modal-role-manager = Manager
workspace-modal-role-staff = Staff
workspace-modal-role-auditor = Auditor

# ── 4f: Workspace card aria-labels ──
terminal-sound-volume-aria = Sound volume
workspace-kds-yellow-threshold-aria = Yellow escalation threshold in minutes
workspace-kds-red-threshold-aria = Red escalation threshold in minutes

# ── Terminal Management feature groups ──
terminal-feature-group-sales = Sales
terminal-feature-group-payments = Payments
terminal-feature-group-inventory-products = Inventory & Products
terminal-feature-group-hardware = Hardware
terminal-feature-group-staff-security = Staff & Security
terminal-feature-group-system = System

# Exit survey (§7 churn prevention)
exit-survey-title = Before you pause...
exit-survey-message = Help us improve — what's the main reason you're pausing?
exit-survey-reason-price = Too expensive
exit-survey-reason-features = Not enough features
exit-survey-reason-competitor = Switching to a competitor
exit-survey-reason-closed = Business closed
exit-survey-reason-break = Taking a temporary break
exit-survey-reason-other = Other
exit-survey-other-placeholder = Please tell us more...
exit-survey-cancel = Go back
exit-survey-submit = Pause subscription

# ── Add-on Marketplace (C4.3) ─────────────────────────────────────
addon-marketplace-title = Add-ons
addon-marketplace-subtitle = Extend your plan with additional features
addon-marketplace-empty = No add-ons available for your current plan.
addon-purchase-button = Add
addon-owned-badge = Active
addon-analytics-name = Advanced Analytics
addon-analytics-desc = Unlock detailed sales reports, trend analysis, and custom date ranges on the Plus plan.
addon-support-name = Priority Support
addon-support-desc = Get faster response times and dedicated support from the kasir.mu team.
addon-storage-name = Extra Cloud Storage
addon-storage-desc = Increase your cloud sync storage quota for larger product catalogs and longer history.
addon-hal-name = Custom HAL Drivers
addon-hal-desc = Load and use custom hardware abstraction layer drivers for specialized POS peripherals.

// ── Local API (Settings → Local API) ──────────────────────────────
settings-section-local-api = Local API
# Shown instead of the controls on a shell that has no local API server.
settings-local-api-desktop-only = The Local API server runs on the desktop app.
settings-nav-local-api = Local API
settings-local-api-intro = Run your own scripts against this register over HTTP. The server listens only on this machine (127.0.0.1) and is off by default.
settings-local-api-enabled = Enable Local API
settings-local-api-port = Port
settings-local-api-port-apply = Apply
settings-local-api-port-invalid = Port must be between 1024 and 65535.
settings-local-api-port-applied = Port updated.
settings-local-api-port-failed = Could not change the port.
settings-local-api-store = Served store
settings-local-api-store-primary = primary
settings-local-api-store-hint = Scripts see exactly one store's data. Switching restarts the server against the selected store's database.
settings-local-api-store-changed = Now serving the selected store.
settings-local-api-store-failed = Could not switch the served store.
settings-local-api-start-failed = Could not start the local API server.
settings-local-api-toggle-failed = Could not change the Local API setting.
settings-local-api-stopped = The local API is stopped. Enable it to start a server on this machine; scripts then use the base URL shown here.
settings-local-api-token-label = Script name
settings-local-api-token-label-placeholder =
    .placeholder = my-integration
settings-local-api-generate = Generate Token
settings-local-api-token = API token
settings-local-api-token-hint = Tokens last at most 24 hours and are limited to the access you choose. Master-data writes need a write scope (for example catalog sync), not the operator key. For a longer-lived integration, create an API key below.
settings-local-api-token-expires = Expires { $expires }
settings-local-api-copy-url = Copy URL
settings-local-api-copy-token = Copy
settings-local-api-url-copied = Base URL copied.
settings-local-api-token-copied = Token copied.
settings-local-api-copy-failed = Copy failed — select the text manually.
settings-local-api-mint-failed = Could not generate a token.
settings-local-api-rotate = Rotate secret
settings-local-api-rotate-warning = Rotating invalidates every minted token immediately, revokes ALL API keys for every store, and changes the operator key. Scripts will need freshly minted tokens and new API keys.
settings-local-api-rotate-confirm = Confirm rotate
settings-local-api-rotate-cancel = Cancel
settings-local-api-rotate-failed = Could not rotate the signing secret.
settings-local-api-rotate-done-keys =
    { $count ->
        [one] Signing secret rotated. { $count } API key was revoked.
       *[other] Signing secret rotated. { $count } API keys were revoked.
    }
settings-local-api-token-preset = Token access
settings-local-api-token-full-access = Full access
settings-local-api-token-full-access-warning = Full access can read and write everything on this machine. Prefer a scoped preset or an API key unless you truly need it.
settings-local-api-token-full-access-ack = I understand this token can read and write everything on this machine.
settings-local-api-secret-shown-once = Copy this secret now — it is shown only once and cannot be shown again.
settings-local-api-secret-dismiss = Dismiss
settings-local-api-preset-accounting = Accounting
settings-local-api-preset-accounting-desc = Read sales including customer references, stock levels and reports. Cannot change anything.
settings-local-api-preset-inventory-sync = Inventory sync
settings-local-api-preset-inventory-sync-desc = Read products and stock, and adjust stock levels. Can change stock; cannot read sales.
settings-local-api-preset-catalog-sync = Catalog sync
settings-local-api-preset-catalog-sync-desc = Read products, categories and reference data; create products and upload product images. Cannot read sales or change stock.
settings-local-api-preset-ecommerce-sync = E-commerce sync
settings-local-api-preset-ecommerce-sync-desc = Read products and stock, adjust stock, create products and update sale status. Cannot read sales.
settings-local-api-preset-dashboard = Dashboard
settings-local-api-preset-dashboard-desc = Read products, stock, reports and analytics. Cannot change anything.
settings-local-api-preset-audit = Audit
settings-local-api-preset-audit-desc = Read the audit log and reports. Cannot change anything.
settings-local-api-preset-terminal = Terminal
settings-local-api-preset-terminal-desc = Read products, categories, reference data and plan info, and upload product images. For paired terminals.
settings-local-api-keys-title = API keys
settings-local-api-keys-intro = Named keys for integrations. Each key works for one store, can be revoked on its own, and its secret is shown only once when created.
settings-local-api-keys-store = Keys for { $store }
settings-local-api-keys-empty = No API keys for this store yet.
settings-local-api-keys-load-failed = Could not load API keys.
settings-local-api-keys-name = Key name
settings-local-api-keys-name-placeholder =
    .placeholder = accounting-export
settings-local-api-keys-preset = Access preset
settings-local-api-keys-preset-choose = Choose a preset…
settings-local-api-keys-expiry = Expires
settings-local-api-keys-expiry-90 = After 90 days
settings-local-api-keys-expiry-365 = After 365 days
settings-local-api-keys-expiry-never = Never expires
settings-local-api-keys-expiry-never-warning = A key that never expires stays valid until you revoke it. Prefer an expiry unless the integration cannot be updated.
settings-local-api-keys-create = Create API key
settings-local-api-keys-create-failed = Could not create the API key.
settings-local-api-keys-copy = Copy key
settings-local-api-keys-copied = API key copied.
settings-local-api-keys-revoke = Revoke
settings-local-api-keys-revoke-warning = Revoke this key? Integrations using it will stop working immediately.
settings-local-api-keys-revoke-confirm = Confirm revoke
settings-local-api-keys-cancel = Cancel
settings-local-api-keys-revoked = Revoked
settings-local-api-keys-revoke-done = API key revoked.
settings-local-api-keys-revoke-failed = Could not revoke the API key.
settings-local-api-keys-revoke-all = Revoke all keys
settings-local-api-keys-revoke-all-warning = Revoke every live API key for this store? Integrations using them will stop working immediately.
settings-local-api-keys-revoke-all-confirm = Confirm revoke all
settings-local-api-keys-revoke-all-done =
    { $count ->
        [one] { $count } API key revoked.
       *[other] { $count } API keys revoked.
    }
settings-local-api-keys-revoke-all-failed = Could not revoke all API keys.
settings-local-api-keys-created = Created { $date }
settings-local-api-keys-expires = Expires { $date }
settings-local-api-keys-last-used = Last used { $date }
settings-local-api-lan-title = LAN access
settings-local-api-lan-intro = Let integrations on the shop network reach this register over TLS. Only named API keys are accepted here — tokens are never accepted on the LAN address. Anyone on the shop network can reach the login door, so API keys must stay secret. Clients verify this register by its certificate fingerprint below. This is separate from the loopback server above: either can run without the other. Do not forward this port from the internet.
settings-local-api-lan-enabled = Enable LAN access
settings-local-api-lan-discovery-enabled = Advertise on the shop network (discovery)
settings-local-api-lan-discovery-hint = Broadcasts only the service name and a short fingerprint prefix so integrations can find this register. It never broadcasts the store name, and discovery is not authentication — clients still need a named API key and must verify the full fingerprint. This is separate from LAN access: it advertises only while LAN access is running.
settings-local-api-lan-discovery-running = Discovery is advertising on the shop network.
settings-local-api-lan-discovery-not-advertising = Discovery is on but not advertising: it advertises only while LAN access is running.
settings-local-api-lan-discovery-error = Discovery could not advertise: { $error }. LAN access itself is unaffected.
settings-local-api-lan-bind = LAN address
settings-local-api-lan-bind-hint = The private IP address of this machine on the shop network. LAN access listens on exactly this address, never on all interfaces.
settings-local-api-lan-suggested = Suggested address: { $bind }
settings-local-api-lan-use-suggested = Use suggested address
settings-local-api-lan-bind-required = Enter the LAN address, or confirm the suggested address, before enabling LAN access.
settings-local-api-lan-port = LAN port
settings-local-api-lan-save = Save LAN settings
settings-local-api-lan-saved = LAN settings saved.
settings-local-api-lan-save-failed = Could not save the LAN settings.
settings-local-api-lan-load-failed = Could not load the LAN status.
settings-local-api-lan-not-running = LAN access is on but not running: { $error }
settings-local-api-lan-not-running-remedy = If this machine got a new address from the router, update the LAN address above and save.
settings-local-api-lan-fingerprint = Certificate fingerprint
settings-local-api-lan-copy-fingerprint = Copy fingerprint
settings-local-api-lan-fingerprint-copied = Fingerprint copied.
settings-local-api-lan-cert-expires = Certificate expires { $date }
settings-local-api-lan-expiry-warning-90 = The LAN certificate expires within 90 days. Rotate it soon; LAN clients will need to pair again with the new fingerprint or PEM.
settings-local-api-lan-expiry-warning-30 = The LAN certificate expires within 30 days. Rotate it now; LAN clients will need to pair again with the new fingerprint or PEM.
settings-local-api-lan-expiry-expired = The LAN certificate has expired, so LAN access will not start. Rotate it to create a new one; LAN clients will need to pair again.
settings-local-api-lan-identity-error = The LAN certificate could not be loaded: { $error }
settings-local-api-lan-identity-remedy = Rotate the certificate below to create a new one; LAN clients will need to pair again.
settings-local-api-lan-cert-export = Show certificate (PEM)
settings-local-api-lan-cert-copy = Copy PEM
settings-local-api-lan-cert-copied = Certificate PEM copied.
settings-local-api-lan-cert-download = Download PEM
settings-local-api-lan-cert-failed = Could not export the LAN certificate.
settings-local-api-lan-rotate = Rotate certificate
settings-local-api-lan-rotate-warning = Rotating creates a new certificate. Every LAN client must pair again with the new fingerprint or PEM, or it will stop connecting.
settings-local-api-lan-rotate-confirm = Confirm rotate certificate
settings-local-api-lan-rotate-cancel = Cancel
settings-local-api-lan-rotate-done = LAN certificate rotated.
settings-local-api-lan-rotate-failed = Could not rotate the LAN certificate.
settings-local-api-lan-tier-free = LAN access needs a paid plan; the current plan does not include LAN access. Upgrade the plan to enable LAN access.
settings-local-api-lan-tier-readonly = Your plan includes LAN reads. LAN writes need the Pro plan or above.
settings-local-api-lan-firewall-title = If clients cannot connect
settings-local-api-lan-firewall-windows = Windows: allow this app on private networks when the firewall prompt appears.
settings-local-api-lan-firewall-macos = macOS: allow Local Network access for this app in system settings.
settings-local-api-lan-firewall-linux = Linux: no prompt is expected; check your firewall allows the LAN port.
settings-local-api-keys-never-used = Never used
settings-local-api-webhooks-title = Webhooks
settings-local-api-webhooks-intro = Send sale, refund, stock and product events to your own server as they happen. Nothing is sent until you create an endpoint, and each endpoint's signing secret is shown only once.
settings-local-api-webhooks-store = Webhooks for { $store }
settings-local-api-webhooks-empty = No webhook endpoints for this store yet.
settings-local-api-webhooks-load-failed = Could not load webhook endpoints.
settings-local-api-webhooks-tier-note = Webhooks need the Pro plan (up to 5 active endpoints per store) or Premium/Enterprise (up to 20). On a lower plan, creating or enabling an endpoint is refused and existing endpoints stay paused, never deleted.
settings-local-api-webhooks-install-rotate-note = Rotating the Local API install secret does not rotate webhook secrets, pause endpoints, or cancel deliveries — webhook secrets have their own rotation below.
settings-local-api-webhooks-name = Endpoint name
settings-local-api-webhooks-name-placeholder =
    .placeholder = accounting-sync
settings-local-api-webhooks-url = Destination URL
settings-local-api-webhooks-url-placeholder =
    .placeholder = https://example.com/hooks/kasirmu
settings-local-api-webhooks-class = Destination class
settings-local-api-webhooks-class-public = Public HTTPS
settings-local-api-webhooks-class-private = Private network (LAN)
settings-local-api-webhooks-class-private-warning = Private destinations may use plain HTTP on your local network: event summaries and signatures travel unencrypted and anyone on that network can read or replay them. Prefer HTTPS where the receiver supports it.
settings-local-api-webhooks-consent = Creating this endpoint sends the selected events to the destination above ({ $class }). Each event carries only a minimised summary — ids, status, totals, stock quantities, changed field names, currency and timestamps. No customer identity, sale lines or payment references are sent.
settings-local-api-webhooks-events = Events
settings-local-api-webhooks-event-sale-completed = Sale completed (sale.completed)
settings-local-api-webhooks-event-sale-voided = Sale voided (sale.voided)
settings-local-api-webhooks-event-refund-created = Refund created (refund.created)
settings-local-api-webhooks-event-stock-changed = Stock changed (stock.changed)
settings-local-api-webhooks-event-stock-low = Stock low (stock.low)
settings-local-api-webhooks-event-product-updated = Product updated (product.updated)
settings-local-api-webhooks-event-product-deleted = Product deleted (product.deleted)
settings-local-api-webhooks-create = Create webhook
settings-local-api-webhooks-create-failed = Could not create the webhook endpoint.
settings-local-api-webhooks-edit = Edit
settings-local-api-webhooks-save = Save changes
settings-local-api-webhooks-cancel = Cancel
settings-local-api-webhooks-update-failed = Could not update the webhook endpoint.
settings-local-api-webhooks-active = Active
settings-local-api-webhooks-paused = Paused
settings-local-api-webhooks-paused-http-410 = Paused — the receiver answered 410 Gone, so this subscription was disabled. Fix the receiver, then enable it again.
settings-local-api-webhooks-paused-licence = Paused — the licence has lapsed past its grace period. Endpoints are paused, never deleted; delivery resumes after renewal for events still inside their retry window.
settings-local-api-webhooks-paused-tier = Paused — the current plan does not include this endpoint. It is kept, not deleted; upgrade or disable another endpoint, then enable it.
settings-local-api-webhooks-paused-reason = Paused ({ $reason })
settings-local-api-webhooks-enable = Enable
settings-local-api-webhooks-disable = Disable
settings-local-api-webhooks-active-failed = Could not change the webhook endpoint state.
settings-local-api-webhooks-last-success = Last success { $date }
settings-local-api-webhooks-last-failure = Last failure { $date }
settings-local-api-webhooks-never = never
settings-local-api-webhooks-dead-letters = { $count } consecutive dead letters
settings-local-api-webhooks-rotate = Rotate secret
settings-local-api-webhooks-rotate-warning = Rotating replaces the signing secret immediately with no grace period: the receiver must be updated with the new secret or every delivery will fail signature checks.
settings-local-api-webhooks-rotate-confirm = Confirm rotate
settings-local-api-webhooks-rotate-failed = Could not rotate the webhook secret.
settings-local-api-webhooks-delete = Delete
settings-local-api-webhooks-delete-warning = Delete this endpoint? Pending deliveries for it will stop and cannot be resumed.
settings-local-api-webhooks-delete-confirm = Confirm delete
settings-local-api-webhooks-delete-done = Webhook endpoint deleted.
settings-local-api-webhooks-delete-failed = Could not delete the webhook endpoint.
settings-local-api-webhooks-ping = Send test ping
settings-local-api-webhooks-ping-delivered = Test ping delivered.
settings-local-api-webhooks-ping-not-delivered = Test ping was not delivered ({ $reason }).
settings-local-api-webhooks-ping-failed = Could not send the test ping.
settings-local-api-webhooks-secret = Webhook signing secret
settings-local-api-webhooks-copy = Copy secret
settings-local-api-webhooks-copied = Webhook secret copied.
settings-local-api-webhooks-deliveries-title = Delivery log
settings-local-api-webhooks-deliveries-empty = No deliveries yet.
settings-local-api-webhooks-deliveries-load-failed = Could not load the delivery log.
settings-local-api-webhooks-deliveries-refresh = Refresh deliveries
settings-local-api-webhooks-delivery-pending = Pending
settings-local-api-webhooks-delivery-delivering = Delivering
settings-local-api-webhooks-delivery-delivered = Delivered
settings-local-api-webhooks-delivery-dead-letter = Dead letter
settings-local-api-webhooks-delivery-cancelled = Cancelled
settings-local-api-webhooks-delivery-attempts = { $count } attempts
settings-local-api-webhooks-delivery-next-retry = Next retry { $date }
settings-local-api-webhooks-delivery-error = Last error: { $code }
settings-local-api-webhooks-requeue = Requeue
settings-local-api-webhooks-requeue-done = Delivery requeued.
settings-local-api-webhooks-requeue-failed = Could not requeue the delivery.

# Settings section scope badges (todo-global-saas-1.md §H)
settings-scope-organization = Organization
settings-scope-legal-entity = Legal Entity
settings-scope-location = Location
settings-scope-workspace = Workspace
settings-scope-terminal = Terminal

# ── Regional configuration (regional slice 3, Business Defaults screen) ──
settings-regional-title = Regional
settings-regional-subtitle = Market facts this location answers for receipts and reports. Blank fields inherit from the legal entity or the organization defaults.
settings-regional-locale = Locale (BCP-47)
settings-regional-locale-placeholder = e.g. id-ID — blank inherits
settings-regional-currency = Currency (ISO-4217)
settings-regional-currency-placeholder = e.g. IDR — blank inherits
settings-regional-currency-inherit = Inherit (scope above)
settings-regional-timezone = Timezone
settings-regional-timezone-inherit = Inherit (scope above)
settings-regional-timezone-utc = UTC (legacy sentinel)
settings-regional-timezone-legacy = legacy value
settings-regional-country = Market anchor (ISO-3166)
settings-regional-country-placeholder = e.g. ID — blank leaves the entity unchanged
settings-regional-country-hint = Resolved through the location's legal entity.
settings-regional-save = Save regional defaults
settings-regional-saving = Saving…
settings-regional-saved = Regional defaults saved.
settings-regional-error-save = Could not save the regional defaults.
settings-regional-error-load = Could not load the regional defaults.
settings-regional-no-location = No location to configure yet.
settings-regional-scope-location = Set at this location
settings-regional-scope-legal-entity = Inherited from the legal entity
settings-regional-scope-organization = Organization default
settings-regional-scope-built-in = Built-in default

# ── Local payment methods (regional slice 6, Business Defaults screen) ──
settings-localpay-title = Local payment methods
settings-localpay-subtitle = Which payment rails this market and site offer.
settings-localpay-code-placeholder = rail code, e.g. qris
settings-localpay-code-required = Payment method code is required
settings-localpay-code-label = Rail code
settings-localpay-label-placeholder = display label, e.g. QRIS
settings-localpay-label-label = Display label
settings-localpay-add = Add rail
settings-localpay-save = Save payment methods
settings-localpay-saving = Saving…
settings-localpay-saved = Payment methods saved.
settings-localpay-static-qr-label = Static QR payload (EMVCo string)
settings-localpay-error-save = Could not save the payment methods.
settings-localpay-error-load = Could not load the payment methods.
settings-localpay-no-location = No location to configure yet.
settings-localpay-empty-list = No rails recorded yet — add the ones this site offers.
settings-localpay-scope-location = Set at this site
settings-localpay-scope-legal-entity = Market default (legal entity)
settings-localpay-qris-autoverify-title = Zero-MDR Push Notification Verification
settings-localpay-qris-autoverify-desc = Automatically verify incoming QRIS payments from Indonesian banking apps (BCA, Mandiri, BRI, Bank Jatim, GoPay, ShopeePay) with 0% payment gateway fees.
settings-localpay-qris-status-active = Active & Listening
settings-localpay-qris-status-inactive = Permission Required
settings-localpay-qris-status-desktop = Desktop / Simulation Mode
settings-localpay-qris-enable-btn = Enable Android Notification Access
settings-localpay-qris-test-btn = Test Notification (Simulate Rp 50.000)
settings-localpay-qris-test-success = Test payment event dispatched!

# ── Store credit (F24, Business Defaults screen) ────────────────────────
# The `credit.*` family had no surface at all before this card: a key, typed
# accessors, a bridge command and setter, both shells registered, and a UI API
# wrapper — but nothing called them. These strings are that surface.
settings-credit-title = Store credit
settings-credit-subtitle = Whether this store offers credit, and on what terms.
settings-credit-enabled = Offer credit sales
settings-credit-limit-label = Credit ceiling
settings-credit-reminder-label = Reminder interval (hours)
# The advisory note. Deliberately explicit: the card makes the ceiling
# SETTABLE, not ENFORCED, and the operator is who would otherwise assume
# otherwise. Removing this line would make the card promise something the
# runtime does not do — the exact defect class this plan keeps finding.
settings-credit-advisory = This ceiling is recorded for your reference. Sales above it are not blocked yet.
settings-credit-save = Save credit settings
settings-credit-saving = Saving…
settings-credit-saved = Credit settings saved.
settings-credit-error-load = Could not load credit settings.
settings-credit-error-save = Could not save credit settings.
settings-credit-error-limit = Enter a valid limit amount.
settings-credit-error-reminder = Enter a valid reminder interval.
# CREDIT-CEILING-UNKNOWN-CURRENCY-01: the ceiling is typed in MAJOR units, so
# the field names the currency it converts with, and withholds itself when that
# currency could not be read.
settings-credit-limit-currency = Entered in { $currency }
settings-credit-currency-unknown = The store's currency could not be read, so no ceiling can be entered.
settings-credit-error-currency = The store's currency could not be read. Reload before setting a ceiling.

# ── Diagnostics (feature-availability verdicts) ──
settings-diagnostics-title = Diagnostics
settings-diagnostics-intro = Why each feature is available or locked for you right now — the same gates the app enforces, with the reason named. Read-only, works offline.
settings-diagnostics-refresh = Refresh
settings-diagnostics-load-failed = Could not load the verdicts. Try again.
settings-diagnostics-list-aria = Feature availability verdicts
settings-diagnostics-status-available = Available
settings-diagnostics-loading = …
settings-diagnostics-reason-server-policy = Blocked by server policy
settings-diagnostics-reason-lifecycle = Subscription ended
settings-diagnostics-reason-tier = Not in this tier
settings-diagnostics-reason-quota = Quota reached
settings-diagnostics-reason-role = Role lacks permission
settings-diagnostics-reason-scope = Out of location scope
settings-diagnostics-feature-supports-qris = QRIS payments
settings-diagnostics-feature-supports-analytics = Analytics
settings-diagnostics-feature-supports-loyalty = Loyalty
settings-diagnostics-feature-supports-daily-dashboard = Daily dashboard
settings-diagnostics-feature-supports-cloud-sync = Cloud sync
settings-diagnostics-feature-sales-history-days = Sales history retention
settings-diagnostics-feature-locations = Location quota
settings-diagnostics-feature-staff-users = Staff accounts quota
settings-diagnostics-feature-pos-instances = POS terminals quota
settings-diagnostics-feature-warehouses = Warehouse stock points quota
settings-diagnostics-detail-tier = Tier: { $tier }
settings-diagnostics-detail-state = State: { $state }
settings-diagnostics-detail-quota = Usage: { $usage } / { $limit }
settings-diagnostics-detail-permission = Permission: { $permission }
settings-diagnostics-detail-scope-covered = Covers this location
settings-diagnostics-detail-scope-not-covered = Does not cover this location
settings-diagnostics-detail-expires = Expires: { $expiresAt }
settings-diagnostics-detail-grace = Grace until: { $graceUntil }
settings-diagnostics-deployment-version = App version: { $version }
settings-diagnostics-deployment-unknown = Could not read the app version.

# ── Receipt format (receipt-format axis, Business Defaults screen) ──
settings-rcptfmt-title = Receipt format
settings-rcptfmt-subtitle = How receipts print at this location.
settings-rcptfmt-content-label = Statutory content
settings-rcptfmt-content-none = No market content configured.
settings-rcptfmt-paper-width = Paper width (mm, 20–120)
settings-rcptfmt-margin-top = Top margin (mm)
settings-rcptfmt-margin-bottom = Bottom margin (mm)
settings-rcptfmt-show-table = Show table number
settings-rcptfmt-show-logo = Print store logo
settings-rcptfmt-save = Save receipt format
settings-rcptfmt-saving = Saving…
settings-rcptfmt-saved = Receipt format saved.
settings-rcptfmt-error-save = Could not save the receipt format.
settings-rcptfmt-error-load = Could not load the receipt format.
settings-rcptfmt-no-location = No location to configure yet.
settings-rcptfmt-source-legal-entity = Market-mandated (legal entity)
settings-rcptfmt-source-terminal = Set at this terminal
settings-rcptfmt-source-workspace = Set at this location
settings-rcptfmt-source-legacy = Inherited from store defaults
settings-rcptfmt-source-unset = Not configured
settings-rcptfmt-element-store_name = Store name
settings-rcptfmt-element-store_address = Store address
settings-rcptfmt-element-tax_id = Tax registration
settings-rcptfmt-element-date = Date
settings-rcptfmt-element-receipt_number = Receipt number
settings-rcptfmt-element-items = Items
settings-rcptfmt-element-subtotal = Subtotal
settings-rcptfmt-element-tax = Tax
settings-rcptfmt-element-total = Total
settings-rcptfmt-element-payments = Payments
# W2-C: statutory-content editor (set_receipt_content_for_entity)
settings-rcptfmt-footer-text = Footer text
settings-rcptfmt-show-tax = Print tax line
settings-rcptfmt-show-currency = Currency symbol prefix
settings-rcptfmt-decimal-separator = Decimal separator
settings-rcptfmt-sep-dot = Dot (1,234.56)
settings-rcptfmt-sep-comma = Comma (1.234,56)
settings-rcptfmt-sep-none = None
settings-rcptfmt-required-fields = Market-mandated elements
settings-rcptfmt-content-save = Save statutory content
settings-rcptfmt-content-saving = Saving…
settings-rcptfmt-content-saved = Statutory content saved.
settings-rcptfmt-content-error-save = Could not save the statutory content.
settings-rcptfmt-content-note = Written at the market-mandated (legal entity) layer — applies to every location of this entity.

# ── Statutory numbering (W2-B, regional numbering axis) ──
settings-fiscalnum-title = Statutory numbering
settings-fiscalnum-subtitle = The number series each legal entity issues its statutory documents from.
settings-fiscalnum-label-entity = Legal entity
settings-fiscalnum-label-kind = Document kind
settings-fiscalnum-kind-receipt = Receipt
settings-fiscalnum-kind-invoice = Invoice
settings-fiscalnum-label-prefix = Prefix
settings-fiscalnum-label-padding = Zero padding
settings-fiscalnum-label-period = Resets
settings-fiscalnum-period-never = Never
settings-fiscalnum-period-daily = Daily
settings-fiscalnum-period-monthly = Monthly
settings-fiscalnum-period-yearly = Yearly
settings-fiscalnum-current-value = Last number issued: { $value }
settings-fiscalnum-current-value-note = Changing prefix, padding or period never resets this counter.
settings-fiscalnum-unset = This pair has no series yet — saving creates one from zero.
settings-fiscalnum-no-entity = No legal entity to number documents for yet.
settings-fiscalnum-save = Save series
settings-fiscalnum-saved = Series saved
settings-fiscalnum-error-load = Could not read the number series.
settings-fiscalnum-error-save = Could not save the number series.
settings-fiscalnum-overview-title = All configured series
settings-fiscalnum-overview-empty = No series configured yet — save one above to see it here.
settings-fiscalnum-overview-col-entity = Legal entity
settings-fiscalnum-overview-col-kind = Document kind
settings-fiscalnum-overview-col-prefix = Prefix
settings-fiscalnum-overview-col-current = Last number
settings-fiscalnum-overview-col-updated = Updated

# EDC Terminals Settings
settings-edc-title = EDC Card Terminals
settings-edc-description = Configure physical EDC payment terminals for card processing.
settings-edc-add = Add EDC Terminal
settings-edc-edit = Edit EDC Terminal
settings-edc-delete = Delete
settings-edc-test = Test Connection
settings-edc-testing = Testing…
settings-edc-empty = No EDC card terminals configured yet.
# Form-validation copy. These two were raw English literals at EdcTerminalsCard.tsx's
# handleSubmit (:160, :165) while every other message in that card came from the bundle.
settings-edc-err-name-required = Terminal name is required
settings-edc-err-address-required = Device address / port is required
settings-edc-status-ready = Ready
settings-edc-status-busy = Busy
settings-edc-status-offline = Offline
settings-edc-status-error = Error
settings-edc-field-name = Terminal Name
settings-edc-field-connection = Connection Type
settings-edc-field-transport = Transport
settings-edc-field-address = Device Address / Port
settings-edc-field-vendor = Hardware Vendor
settings-edc-field-model = Terminal Model
settings-edc-name-placeholder =
    .placeholder = e.g. BCA Counter 1
settings-edc-address-wired-placeholder =
    .placeholder = COM3 or /dev/ttyUSB0
settings-edc-address-wireless-placeholder =
    .placeholder = 192.168.1.188:9000 or MAC address
settings-edc-vendor-placeholder =
    .placeholder = e.g. ingenico, verifone, pax
settings-edc-model-placeholder =
    .placeholder = e.g. iPP320, A920
settings-edc-field-active = Active for Payment
settings-edc-conn-wired = Wired
settings-edc-conn-wireless = Wireless
settings-edc-default-select = Register Default EDC Terminal
# Round 210: the literals left in EdcTerminalsCard's render. "Register Default"
# at :323 was the same phrase this key already carried, minus the words "EDC
# Terminal" — the badge and the button were never distinguished, so the badge
# now gets its own key instead of reusing this one with different text.
settings-edc-default-badge = Register Default
settings-edc-set-default = Set as Default
settings-edc-loading = Loading…
settings-edc-save = Save Terminal
settings-edc-saving = Saving…
settings-edc-toggle = Toggle
settings-edc-detail-address = Address:
settings-edc-detail-vendor = Vendor:
settings-edc-detail-model = Model:
settings-edc-default-auto = Auto (Earliest Created)
settings-edc-saved = EDC Terminal saved successfully.
settings-edc-deleted = EDC Terminal deleted.
# Failure fallbacks — what the operator sees when the backend sent no message.
settings-edc-load-failed = Could not load the EDC terminals
settings-edc-status-failed = Could not read the terminal status
settings-edc-delete-failed = Could not delete the terminal
settings-edc-delete-confirm = Are you sure you want to delete this EDC terminal?

# Quarantined Sync Conflicts Panel (Dead-letter recovery)
sync-conflicts-panel-title = Quarantined Sync Conflicts
sync-conflicts-panel-empty = No dead-lettered conflicts.
sync-conflicts-panel-table-aria = Quarantined conflicts table
sync-conflicts-col-action = Action
sync-conflicts-col-attempts = Attempts
sync-conflicts-col-error = Last Error
sync-conflicts-col-actions = Actions
sync-conflicts-retry = Retry
sync-conflicts-retrying = Retrying…
sync-conflicts-retry-aria = Retry sync for item { $id }
sync-conflicts-requeue-all = Requeue All
sync-conflicts-requeueing-all = Requeueing ({ $current }/{ $total })…
sync-conflicts-requeue-all-aria = Requeue all quarantined sync conflicts
# Round 220. The panel used to render `String(e)` into a role="alert", so a raw IPC
# rejection reached the operator. The bulk case additionally ABORTED on the first
# refusal — and a refusal is normal here: requeue_remote_failure returns
# CoreError::NotFound for an item that is no longer dead-lettered (remote.rs:192-195),
# which is exactly what happens when the same item was requeued from its row button.
sync-conflicts-load-failed = Could not load the quarantined conflicts
sync-conflicts-requeue-failed = Could not requeue this conflict
sync-conflicts-requeue-partial = Some conflicts could not be requeued
sync-conflicts-payload-inspect = Inspect
sync-conflicts-payload-hide = Hide
sync-conflicts-payload-inspect-aria = Inspect payload for item { $id }
sync-conflicts-payload-hide-aria = Hide payload for item { $id }
sync-conflicts-payload-copy = Copy JSON
sync-conflicts-payload-copied = Copied!
sync-conflicts-badge-aria = { $count } quarantined sync conflicts

# Android In-App Self-Updater
settings-updater-title = Application Updates
receipts-drawer-kick-failed = Could not open the cash drawer. Check the device.
settings-pos-hardware-failed = The hardware action failed. Check the device and try again.
settings-updater-check-failed = Could not check for updates. Try again.
settings-updater-download-failed = Could not download the update. Try again.
settings-updater-install-failed = Could not install the update. Try again.
settings-updater-retry-btn = Try Again
settings-updater-subtitle = Check for and install Android POS system updates safely.
settings-updater-current-version = Current Version: { $version }
settings-updater-latest-version = Available Version: v{ $version }
settings-updater-check-btn = Check for Updates
settings-updater-checking = Checking for updates…
settings-updater-up-to-date = Your application is up to date.
settings-updater-available-banner = A newer version is available for your device!
settings-updater-download-btn = Download Update ({ $size })
settings-updater-install-btn = Install Update Now
settings-updater-ready-banner = Ready to install update (v{ $version }).
settings-updater-installer-open = The Android installer is open. Confirm the update there; this screen will reopen when the new version starts.
settings-updater-installer-unavailable = The Android package installer did not open. Install the downloaded update from your file manager, or check that this app may install unknown apps.
settings-updater-installer-retry = Try the installer again
settings-updater-permission-btn = Grant Install Permission
settings-updater-permission-note = Android requires permission to install packages from this app.
settings-updater-progress = Downloading: { $percent }% ({ $speed } MB/s)
settings-updater-eta = Estimated time remaining: { $eta }s
settings-updater-backup-creating = Creating pre-update database backup…
settings-updater-error-prefix = Update error: { $error }
settings-updater-offline-warning-title = Unsynced Transactions Detected
settings-updater-offline-warning-body = You have { $count } unsynced transactions in your offline queue. Please sync them with the cloud before updating to prevent potential data loss.
settings-updater-offline-sync-now = Sync Now
settings-updater-offline-ignore-proceed = Proceed Anyway
settings-updater-cancel = Cancel
settings-updater-android-only = In-app updates are available for Android only.
# Shown when the release manifest states a floor ABOVE the running build. The
# update path stays open on purpose: stranding the devices furthest behind would
# be the worst reading, so this warns rather than blocks.
settings-desktop-updater-title = Application Updates
settings-desktop-updater-subtitle = Check whether this build is current and install a newer release in place. A database backup is taken before anything is replaced.
settings-desktop-updater-current-version = Current version: { $version }
settings-desktop-updater-available-version = Available: v{ $version }
settings-desktop-updater-below-minimum = This release requires v{ $minimum } or newer, so it cannot be installed from this build. Download the current version from the website and install it.
settings-desktop-updater-checking = Checking for updates…
settings-desktop-updater-up-to-date = This build is the latest release. The app also checks on its own at startup.
settings-desktop-updater-unknown = Could not reach the update server. The update status of this build is unknown.
settings-desktop-updater-installed = The update is installed. Close and reopen the app to start the new version.
settings-desktop-updater-check-again = Check again
settings-desktop-updater-install = Install update
settings-desktop-updater-installing = Installing…
settings-desktop-updater-downloading = Downloading… { $percent }%
settings-desktop-updater-backing-up = Backing up…
settings-desktop-updater-retry = Try again
settings-desktop-updater-error = The update did not install: { $error }
settings-desktop-updater-download-website = Open the download page
settings-updater-below-minimum-banner = This version is no longer supported. Install the update below to stay current.
settings-updater-no-device-build = A newer version exists, but it has no build for this device. Download the current version from the website and install it over this app.
settings-updater-below-minimum-reinstall = This version is no longer supported. Download the latest version from the website and install it over this app.
settings-updater-download-website-btn = Open the download page



# Round 212 - the last literals across the settings surfaces, plus the staff
# footer's refresh button.
staff-refresh-aria = Refresh staff data
sync-conflicts-payload-title = JSON Payload
update-notes-title = Changelog
data-mgmt-restore-unreadable = Could not read the backup generations beside the database.
terminal-hardware-error-save-profile = Failed to save hardware profile

# Wave 7 - LAN terminal pin enrolment (Settings -> Devices & Connectivity).
settings-section-lan-peers = LAN terminals
settings-lan-peers-intro = Terminals that connected with the shop passphrase but are not pinned yet wait here for your approval.
settings-lan-peers-warning = An approved pin takes effect at the next desktop start. Approving the first terminal closes enrolment for other terminals at that restart — they will need approval here before they can connect.
settings-lan-peers-empty = No terminals are waiting for approval.
settings-lan-peers-approve = Approve
settings-lan-peers-reject = Reject
settings-lan-peers-approved = Terminal approved. The pin takes effect at the next desktop start.
settings-lan-peers-rejected = Terminal rejected.
settings-lan-peers-action-failed = Could not update the terminal.
settings-lan-peers-load-failed = Could not load pending terminals.
settings-lan-peers-desktop-only = LAN terminals are managed on the desktop app.
settings-lan-peers-first-seen = First seen { $date }
settings-lan-peers-last-seen = Last seen { $date }
# General Ledger (Phase 8) — settings screen.
settings-nav-general-ledger = General Ledger
settings-ledger-intro = Seed a standard chart of accounts, then map each journal purpose to an account. Checkout posting switches on as soon as an active revenue mapping exists.
settings-ledger-chart-title = Chart of accounts
settings-ledger-chart-hint = Seeding is idempotent: existing accounts are kept exactly as they are.
settings-ledger-seed = Seed standard chart
settings-ledger-seeded = { $count } accounts created.
settings-ledger-loading = Loading…
settings-ledger-empty = No accounts yet. Seeding creates the 16-account standard chart.
settings-ledger-col-code = Code
settings-ledger-col-name = Name
settings-ledger-col-type = Class
settings-ledger-col-status = Status
settings-ledger-active = Active
settings-ledger-inactive = Inactive
settings-ledger-mappings-title = Posting mappings
settings-ledger-posting-on = Posting is ON for this store: completed sales write balanced journals.
settings-ledger-posting-off = Posting is OFF: no active revenue mapping, so checkout behaves as before.
settings-ledger-mappings-empty = No mappings configured yet.
settings-ledger-col-purpose = Purpose
settings-ledger-col-method = Tender method
settings-ledger-method-placeholder = e.g. cash
settings-ledger-col-account = Account
settings-ledger-col-actions = Actions
settings-ledger-purpose-revenue = Revenue
settings-ledger-purpose-returns = Returns
settings-ledger-purpose-tender = Tender
settings-ledger-type-asset = Asset
settings-ledger-type-liability = Liability
settings-ledger-type-equity = Equity
settings-ledger-type-revenue = Revenue
settings-ledger-type-cogs = Cost of goods sold
settings-ledger-type-expense = Expense
settings-ledger-disable = Disable
settings-ledger-enable = Enable
settings-ledger-save-mapping = Save mapping
settings-ledger-mapping-saved = Mapping saved.
settings-ledger-trial-title = Trial balance
settings-ledger-trial-empty = No journals posted yet.
settings-ledger-col-debit = Debit
settings-ledger-col-credit = Credit
settings-ledger-totals = Totals
settings-ledger-balanced = Debits equal credits.
settings-ledger-unbalanced = Debits and credits differ — inspect the journals.
settings-ledger-purpose-expense = Payout expense
settings-ledger-purpose-cash = Payout cash account
settings-ledger-purpose-receivable = Receivable control account
settings-ledger-purpose-payable = Payable control account
settings-ledger-col-amount = Amount
settings-ledger-statements-title = Financial statements
settings-ledger-period-start = Period start
settings-ledger-period-end = Period end
settings-ledger-as-of = Balance sheet as of
settings-ledger-income-title = Income statement
settings-ledger-income-empty = No revenue or expense postings in this period.
settings-ledger-revenue-total = Revenue
settings-ledger-cogs-total = Cost of goods sold
settings-ledger-expense-total = Expenses
settings-ledger-net-income = Net income
settings-ledger-balance-title = Balance sheet
settings-ledger-balance-empty = No asset, liability, or equity postings yet.
settings-ledger-assets-total = Total assets
settings-ledger-liabilities-total = Total liabilities
settings-ledger-equity-total = Total equity
settings-ledger-liabilities-equity-total = Liabilities, equity, and net income
settings-ledger-balance-balanced = Assets equal liabilities plus equity. The books balance.
settings-ledger-balance-unbalanced = Assets do not equal liabilities plus equity — inspect the journals.
settings-ledger-purpose-cogs = Cost of goods sold
settings-ledger-purpose-inventory = Inventory
settings-ledger-purpose-tax = Tax payable
settings-ledger-journals-title = Journals
settings-ledger-journals-hint = Journals are immutable. A correction posts a mirrored reversal journal and leaves the original readable.
settings-ledger-journals-empty = No journals posted yet.
settings-ledger-col-date = Posted
settings-ledger-col-source = Source
settings-ledger-col-description = Description
settings-ledger-col-direction = Side
settings-ledger-inspect = Inspect
settings-ledger-inspect-journal = Inspect journal { $id }
settings-ledger-journal-lines-title = Journal lines
settings-ledger-debit = Debit
settings-ledger-credit = Credit
settings-ledger-reverse-reason = Reason (optional)
settings-ledger-reverse = Post reversal
settings-ledger-reversed = Reversal posted.
settings-ledger-already-reversed = This journal was already reversed.
