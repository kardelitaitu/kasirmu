# shared-ui/locales/staff.ftl — Staff management

# Both staff pages (staff, roles) are registered `fullscreen`, so neither has
# a sidebar; this labels the page-level back button that returns to the
# workspace picker.
staff-back-aria = Back to workspaces
# Screen title rendered beside the staff management icon in the header lead.
staff-management-title = Staff Management
# Names the Staff / Roles / Trash tab strip in the page header.
staff-tabs-aria = Staff, roles and trash
# Status strip (components/StaffManagementFooter.tsx). A fullscreen route
# renders without AppLayout, so the app's own StatusBar is absent and the page
# reports its own state. The counts are the loaded snapshot's, never an
# assumption: a load that has not completed prints nothing.
    { $count ->
        [one] { $count } staff member
       *[other] { $count } staff members
    }
    { $count ->
        [one] { $count } role
       *[other] { $count } roles
    }
staff-footer-updated = Updated { $time }
staff-add-button = Add Staff
staff-empty = No staff members yet.
staff-empty-cta = Add your first staff member
staff-col-name = Name
staff-col-role = Role
staff-col-workspace = Workspace
staff-col-phone = Phone
staff-status-active = Active
staff-status-inactive = Inactive

// ── Roster (stat row + toolbar) ─────────────────────────────────────
staff-stat-total = Total
staff-search =
    .aria-label = Search staff
    .placeholder = Search name, username or ID
staff-filter-all = All
staff-sort =
    .aria-label = Sort staff by
staff-no-matches = No staff match your search
staff-edit-aria =
    .aria-label = Edit { $name }
staff-deactivate-aria =
    .aria-label = Deactivate { $name }
staff-restore-aria =
    .aria-label = Reactivate { $name }
staff-modal-add-title = Add Staff Member
staff-modal-edit-title = Edit Staff Member
staff-field-username-label = Username *
staff-username-placeholder =
    .placeholder = e.g. jane
staff-field-name-label = Display Name *
staff-name-placeholder =
    .placeholder = e.g. Jane Smith
staff-field-pin-edit-label = New PIN (leave blank to keep current)
staff-field-pin-label = PIN * (4+ characters)
staff-pin-edit-placeholder =
    .placeholder = Leave blank to keep current
staff-pin-placeholder =
    .placeholder = Enter PIN
staff-field-role-label = Role *
staff-role-permissions-label = Role permissions
# The detail drawer's four card headings (round 211). Every field inside the
# cards was already keyed; only the headings that name each card were literals
# at StaffDetailDrawer.tsx:852, :927, :1131 and :1219.
staff-drawer-account-credentials = Account Credentials
staff-drawer-role-permissions = Role & Permissions
staff-drawer-employment = Employment & Details
staff-drawer-emergency-contact = Emergency Contact
staff-role-select-default = Select a role…
staff-btn-cancel = Cancel
staff-btn-update = Update
staff-btn-create = Create
staff-error-username-required = Username is required
staff-error-display-name-required = Display name is required
staff-error-role-required = Please select a role
staff-error-pin-length = PIN must be at least 4 characters
staff-error-save-failed = Failed to save staff member
# C1.1: subscription tier staff-user limit reached (Free 1 / Plus 5 / Pro 20).
staff-error-quota-limit = Your plan allows a limited number of staff. Upgrade to add more team members.
staff-upgrade-cta = Upgrade plan
staff-error-workspaces-failed = Failed to load workspace settings
staff-table-aria = Staff members
staff-field-username-aria = Username
staff-field-name-aria = Display Name
staff-field-pin-aria = PIN
staff-error-load = Failed to load staff data
staff-retry = Retry

# ── Workspace Data Unavailable (STAFF-08) ────────────────────────────────
staff-workspaces-unavailable = Workspace data unavailable
staff-workspaces-unavailable-hint = Could not load workspace assignments. Staff data below is still current.

# ── Deactivate Confirmation (STAFF-10) ───────────────────────────────────
staff-deactivate-confirm-title = Deactivate staff member?
staff-deactivate-confirm-body = This will remove { $name }'s access to all stores immediately. They can be reactivated later. Continue?
staff-deactivate-confirm-confirm = Deactivate
staff-deactivate-confirm-cancel = Cancel

# ── Toast Notifications ───────────────────────────────────────────────────
staff-toast-created = { $name } created successfully
staff-toast-updated = { $name } updated successfully
staff-toast-deactivated = { $name } deactivated
staff-toast-restored = { $name } restored

# ── Assignment Access (ADR #35 D5 / spec 0048) ──────────────────────────
staff-assignment-section-label = Assignment Access
staff-assignment-global = All branches & workspaces
staff-assignment-scoped = Restrict by branch or workspace
staff-assignment-branches-label = Branches
staff-assignment-workspaces-label = Workspaces
staff-assignment-all-branches = All branches
staff-assignment-all-workspaces = All workspaces
staff-assignment-all-workspaces-short = All

# ── Assignment Resource Scope (ADR #47 ruling 1A) ──────────────────────
staff-assignment-resource-label = Resource scope
staff-assignment-resource-organization = Organization-wide (all locations)
staff-assignment-resource-legal-entity = Legal entity
staff-assignment-resource-location = Location
staff-assignment-resource-location-select = Choose a location
staff-assignment-resource-entity-select = Choose a legal entity
staff-assignment-resource-empty-hint = No matching resources available.
staff-assignment-resource-required-hint = Choose a resource to scope this assignment.

# ── Staff Login ──────────────────────────────────────────────────────────
staff-login-step-username = Enter your username
staff-login-progress-aria = Login progress
staff-login-username-placeholder =
    .placeholder = Username
staff-login-username-aria =
    .aria-label = Username
staff-login-next = Next
staff-login-pin-section-aria = PIN entry — type digits on your keyboard or use the on-screen keypad
staff-login-pin-aria = PIN entry: { $length } of { $max } digits
staff-login-keypad-aria = Numeric keypad
staff-login-clear = Clear
staff-login-clear-aria =
    .aria-label = Clear
staff-login-backspace-aria =
    .aria-label = Backspace
staff-login-digit-aria =
    .aria-label = { $digit }
staff-login-submit = Login
staff-login-submitting = Logging in…
staff-login-error-connection = Could not verify username. Check your connection.
staff-login-back = ← Back
staff-login-copyright = © 2026 kasir.mu. All rights reserved.
staff-login-attempts-remaining = ({ $count } attempt{ $count -> [1] { "" } *{ "s" } } remaining)
staff-login-lockout = Locked out. Try again in { $seconds }s
staff-login-recent-label = Quick Login
staff-login-recent-aria = Recent staff accounts
staff-login-recent-remove-aria = Remove { $user } from quick login

# ── Fast User Switching (ADR #6) ──────────────────────────────────────────

staff-login-close-aria = Close
staff-login-last-login-title = Last login timestamp for this device
# Visible footer text. The English previously read "Last login: " glued to the
# timestamp as bare JSX text, which the audit's scanner initially missed
# because the node is text-then-expression rather than text alone.
staff-login-last-login = Last login: { $time }
staff-login-next-aria = Next

fastpin-switch-user = Switch User
fastpin-active-user = Active: { $name }
fastpin-enter-pin = Enter PIN for { $user }

# ── Session Lock Screen (i18n parity fix) ────────────────────────────────
staff-login-title = kasir.mu
session-lock-title = Session locked
session-lock-expired = Session expired. Please log in again.
session-lock-invalid-pin = Invalid PIN
session-lock-pin-aria = PIN: { $length } of { $max } digits entered
session-lock-pad-aria = PIN pad
session-lock-lockout = Wait { $seconds }s.

# ── Connection Status (shared between StaffLoginScreen + SessionLockScreen) ──
staff-login-connection-auth = Auth
staff-login-connection-sync = Sync

# ── ADR #35 D6 user profile (spec 0049) ─────────────────────────────────

staff-profile-incomplete = Profile incomplete
staff-profile-incomplete-edit-hint = Complete this member's profile to unlock role and workspace assignment.
staff-profile-section-label = Profile
staff-field-dob-label = Date of Birth *
staff-field-dob-aria = Date of birth (required)
staff-field-phone-label = Phone *
staff-field-phone-aria = Phone number (required)
staff-field-national-id-type-label = National ID Type *
staff-field-national-id-type-aria = National ID type (required)
staff-national-id-type-select = Select type
staff-national-id-type-ssn = SSN (US)
staff-national-id-type-nik = NIK / KTP (Indonesia)
staff-field-national-id-label = National ID *
# ADR #35 D6: shown instead of the required-marker label when the viewer holds
# no `staff:read_identity`, so the identity record is withheld and left
# unchanged on save. A field the viewer cannot fill must not read as required.
staff-field-national-id-label-hidden = National ID (hidden)
staff-identity-withheld-hint = You do not have permission to view this member's identity documents. They are left unchanged when you save.
staff-field-national-id-aria = National ID number (required)
staff-field-email-label = Email *
staff-field-email-aria = Email address (required)
staff-field-pay-label = Monthly Take-Home Pay *
staff-field-pay-aria = Monthly take-home pay (required)
staff-field-emergency-name-label = Emergency Contact *
staff-field-emergency-name-aria = Emergency contact name (required)
staff-field-emergency-phone-label = Emergency Contact Phone *
staff-field-emergency-phone-aria = Emergency contact phone (required)
staff-field-job-title-label = Job Title
staff-field-job-title-aria = Job title
staff-field-notes-label = Notes
staff-field-notes-aria = Notes
staff-field-address-label = Address
staff-field-address-aria = Address
staff-field-tax-id-label = Tax ID
staff-field-tax-id-aria = Tax ID
staff-field-hire-date-label = Hire Date
staff-field-hire-date-aria = Hire date

# Per-field validation errors (localized, shown inline)
staff-error-dob-required = Date of birth is required.
staff-error-phone-required = Phone number is required.
staff-error-national-id-type-required = National ID type is required.
staff-error-national-id-required = National ID is required.
staff-error-email-required = Email address is required.
staff-error-pay-required = Monthly take-home pay is required.
staff-error-emergency-name-required = Emergency contact name is required.
staff-error-emergency-phone-required = Emergency contact phone is required.
staff-error-email-invalid = Enter a valid email address.
staff-error-phone-invalid = Phone must be in +country number format.
staff-error-national-id-invalid = National ID must be 9 digits (SSN) or 16 digits (NIK).
staff-error-pay-invalid = Enter a positive amount.
staff-error-dob-invalid = Use YYYY-MM-DD format.

# C2.2: Pro→Premium approaching-limit banner (16+ staff, Pro caps at 20).
staff-limit-approaching-premium = You are nearing the Pro plan's 20-staff limit. Upgrade to Premium for up to 50 staff.
staff-limit-approaching-premium-cta = Upgrade to Premium

# ── Role authoring (ADR #47 ruling 4) ────────────────────────────────
# A custom role is a named permission-set row. The picker is fed by the
# permission registry, so no key name is hardcoded in the UI.
role-authoring-subtitle = Built-in roles are defaults; custom roles are permission sets you author.
# Header action on the Roles tab. Also the title of the create popup, so the
# button and the dialog it opens read the same.
role-create = Add New Role
role-list-aria = All roles
role-empty-title = No roles yet
role-badge-builtin = Built-in
role-badge-custom = Custom
role-grant-count = { $count ->
    [one] 1 permission
   *[other] { $count } permissions
  }
role-edit = Edit
role-edit-aria = Edit the { $name } role
role-delete = Delete
role-delete-aria = Delete the { $name } role
# Three labels for two different kinds of thing, because the number that is
# allowed to gate Delete is not the number that counts people.
# reference_count spans four foreign-key tables and create_user writes two of
# them for one person, so anything worded as accounts must come from
# holder_count — which the backend computes with the same predicate
# authorization uses, not by arithmetic over rows. grant_count is workspace
# configuration that blocks a delete while nobody holds anything: -grants only
# continues an accounts sentence, and -grants-only stands in for the case
# where there are no accounts at all to continue.
role-in-use-accounts = { $count ->
    [one] Used by 1 account
   *[other] Used by { $count } accounts
  }
role-in-use-grants = { $count ->
    [one] and 1 workspace grant
   *[other] and { $count } workspace grants
  }
role-in-use-grants-only = { $count ->
    [one] Carries 1 workspace grant
   *[other] Carries { $count } workspace grants
  }
role-editor-edit-title = Edit role
role-field-name = Role name
role-field-description = Role description
role-field-permissions = Permissions
role-perm-sensitive = Sensitive
role-cancel = Cancel
role-save = Save role
role-saved = Saved the { $name } role.
role-deleted = Moved the { $name } role to the trash.
role-delete-confirm-title = Delete this role?
role-delete-confirm-body = Accounts holding { $name } will lose its permissions. The role goes to the trash, where it can be restored for 90 days.

# Who holds a role, per holder. The collapsed row already states the same
# total via role-in-use-accounts, and both read holder_count, which core
# computes for both from ONE shared WHERE clause — so the number on the row
# and the list underneath it cannot disagree. That is the property the old
# single label could not have, because its number came from summing rows.
# reference_count still gates Delete above these, and rightly so: it counts
# foreign-key rows, which is exactly what blocks a deletion.
role-holders-toggle = Holders
role-holders-aria = Show the accounts holding the { $name } role
role-holders-list-aria = Accounts holding the { $name } role
role-holders-count = { $count ->
    [one] 1 account
   *[other] { $count } accounts
  }
role-holders-loading = Loading holders…
role-holders-error = Could not load holders.
role-holders-none = No accounts hold this role.
role-holders-more = { $count ->
    [one] and 1 more
   *[other] and { $count } more
  }
role-holders-inactive = inactive
role-holders-scope-legacy = No assignment record
role-holders-scope-organization = Organization-wide
role-holders-scope-legal-entity = Legal entity { $id }
role-holders-scope-location = Location { $id }
role-holders-dims-all = all branches and workspaces
role-holders-dims-branches = { $count ->
    [one] 1 branch
   *[other] { $count } branches
  }
role-holders-dims-workspaces = { $count ->
    [one] 1 workspace
   *[other] { $count } workspaces
  }
role-holders-dims-both-lists = { $branches } branches, { $workspaces } workspaces

# ── Trash (staff:delete · 90-day retention) ─────────────────────────
# A staff member or a custom role is soft-deleted into the trash and purged
# after TRASH_RETENTION_DAYS (90) in kasirmu-core. The backend owns that
# window -- its reads run the sweep before they answer -- so the day count
# below is the operator's cue to restore a row in time, never the thing that
# decides the row has expired.
staff-tab-trash = Trash
staff-trash-intro = Deleted staff and roles stay here for 90 days before permanent deletion. Restoring a staff member brings them back inactive.
staff-trash-staff-section = Deleted staff
staff-trash-roles-section = Deleted roles
staff-trash-empty = Nothing in the trash
staff-trash-days-left =
    { $days ->
        [one] { $days } day before permanent deletion
       *[other] { $days } days before permanent deletion
    }
staff-trash-restore = Restore
staff-trash-restore-staff-aria =
    .aria-label = Restore { $name }
staff-trash-restore-role-aria =
    .aria-label = Restore the { $name } role
staff-trash-error = Could not load the trash
staff-trash-restore-failed = Could not restore. Try again.

# ── Delete (staff:delete) ───────────────────────────────────────────
staff-delete-aria =
    .aria-label = Delete { $name }
staff-delete-confirm-title = Delete staff member?
staff-delete-confirm-body = { $name } will be moved to the trash and removed for good after 90 days. Restore them from the Trash tab before then. Continue?
staff-delete-confirm-confirm = Delete
staff-delete-confirm-cancel = Cancel
staff-toast-deleted = { $name } moved to the trash
staff-delete-failed = Could not delete staff member
role-restored = Restored the { $name } role.

# ── Impersonation (operator:impersonate) ───────────────────────────
staff-impersonate-aria =
    .aria-label = Impersonate { $name }
staff-impersonating-banner = Impersonating { $name }
staff-impersonating-stop = Stop
staff-impersonating-stop-aria = Stop impersonation
staff-impersonate-started = Now impersonating { $name }
staff-impersonate-failed = Could not start impersonation

# ── Multi-Organization switching (SaaS-3 L194) ────────────────────
org-switcher-default = Organization
org-switcher-trigger = Switch organization
org-switcher-list = Choose organization
org-switcher-pin-title = Switch organization
org-switcher-pin = Organization PIN
org-switcher-invalid-pin = Incorrect PIN or not assigned to this organization
org-switcher-cancel = Cancel
org-switcher-confirm = Switch
org-selector-default = Default organization
org-selector-label = Organization

# Explicit submit for a PIN pad. Shown whenever this device does not already know
# how long the PIN is, so the pad never has to guess when the entry is finished.
pin-confirm = Confirm
