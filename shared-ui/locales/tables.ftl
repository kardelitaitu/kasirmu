# shared-ui/locales/tables.ftl — Table management

tables-title = Table Management
tables-all = All
tables-available = Available
tables-occupied = Occupied
tables-reserved = Reserved
tables-cleaning = Cleaning
tables-management-label = Table management
tables-floorplan-label = Floor plan
tables-detail-label = Table detail
tables-capacity-label = Capacity: { $capacity }
tables-status-label = Status: { $status }
tables-section-label = Section: { $section }
tables-mark-available = Mark Available
tables-mark-reserved = Mark Reserved
tables-release = Release
tables-action-error = Could not update this table.
tables-status-unknown = Unknown status
tables-table-label = { $name }, { $status }
tables-load-error = Could not load the floor plan.
tables-bills-unknown = Could not check which tables have an open tab.
tables-empty = No tables configured yet.
tables-empty-desc = Add tables to build your floor plan.
tables-empty-filtered = No tables in this section.
tables-assign-to-order = Select for Order
tables-resume-tab = Resume Tab / Order
tables-active-tab-label = Active Tab: { $label }
tables-add-table = Add Table
tables-edit-table = Edit Table
tables-delete-table = Delete Table
tables-delete-confirm = Are you sure you want to delete table { $name }?
tables-name-label = Table Name
tables-capacity-input-label = Capacity (Seats)
tables-section-input-label = Section
tables-name-placeholder = e.g. Table 1, T12, VIP 1
tables-section-placeholder = e.g. Main, Patio, Bar
tables-shape-label = Shape
tables-shape-circle = Circle
tables-shape-square = Square
tables-shape-rectangle = Rectangle
tables-shape-booth = Booth
tables-arrange-mode = Arrange Tables
tables-done-arranging = Done Arranging
tables-save-table = Save Table
tables-release-confirm-title = Table has an active tab ({ $amount })
tables-release-confirm-desc = Releasing will mark the table as available without closing or settling this unpaid bill. Are you sure?
tables-confirm-release = Confirm Release
tables-active-tab-short = Open Tab
tables-print-bill = Print Bill
tables-move-table = Move Table
tables-move-table-title = Move Table { $from }
tables-move-table-select-prompt = Select an available destination table:
tables-move-table-no-available = No available tables to move to.
tables-move-table-confirm = Move to { $to }
tables-merge-table = Merge Table
tables-merge-table-title = Merge Table { $from }
tables-merge-table-select-prompt = Select an occupied destination table to merge with:
tables-merge-table-no-occupied = No other occupied tables with active tabs to merge with.
tables-merge-table-confirm = Merge into { $to }
tables-toast-moved = Moved Tab from { $from } to { $to }
tables-toast-move-failed = Failed to move table
tables-toast-merged = Merged Table { $from } into { $to }
tables-toast-merge-failed = Failed to merge tables
# The stored tab record could not be read, so move/merge wrote nothing and the
# original tab is untouched. A refusal, not a failure to retry blindly.
tables-toast-tab-unreadable = Could not read this tab, so nothing was changed. Try again.
# Refusals, not failures: two tabs whose money settings differ cannot become one tab
# without changing what one of them costs. The source tab is left exactly as it was.
tables-toast-merge-refused-currency = { $from } and { $to } were rung up in different currencies, so they cannot share one tab. Settle one tab, then merge.
tables-toast-merge-refused-discount = { $from } and { $to } have different discounts, so merging them would drop one. Settle one tab, then merge.
tables-toast-merge-refused-service = { $from } and { $to } have different service charges, so merging them would drop one. Settle one tab, then merge.
tables-toast-merge-refused-tip = { $from } and { $to } have different tips, so merging them would drop one. Settle one tab, then merge.
tables-toast-bill-printed = Bill printed for { $table }
tables-toast-bill-print-failed = Failed to print bill
tables-tab-conflict-warning = { $terminal } is currently editing this tab
tables-tab-takeover = Take Over Tab
tables-toast-takeover-success = Took over tab from { $terminal }
tables-reserve-table = Reserve Table
tables-reserve-table-title = Reserve Table { $table }
tables-reserve-name-label = Guest Name
tables-reserve-name-placeholder = e.g. John Doe
tables-reserve-phone-label = Contact / Phone
tables-reserve-phone-placeholder = e.g. 08123456789
tables-reserve-time-label = Reservation Time
tables-reserve-time-placeholder = e.g. 19:00
tables-reserve-notes-label = Notes / Special Requests
tables-reserve-notes-placeholder = e.g. Window seat, Birthday
tables-reserve-confirm = Confirm Reservation
tables-toast-reserved = Table { $table } reserved for { $guest }
tables-seat-guests = Seat Guests
tables-toast-guests-seated = Guests seated at Table { $table }
# The reservation exists but its pre-ordered lines could not be read. Nothing was
# written: seating it blind would have parked an empty tab and deleted the pre-order.
tables-toast-reservation-unreadable = Could not read this reservation, so nothing was changed. Try again.
tables-manage-sections = Manage Sections
tables-manage-sections-title = Manage Sections
tables-new-section-placeholder = e.g. Patio, Rooftop, VIP
tables-add-section-btn = Add Section
tables-section-no-tables = 0 tables
tables-section-table-count = { $count } tables
tables-rename-section = Rename
tables-delete-section = Delete
tables-delete-section-confirm = Delete section "{ $section }"? Tables in this section will be moved to Main.
tables-toast-section-added = Section "{ $section }" added
tables-toast-section-renamed = Renamed section to "{ $section }"
tables-toast-section-deleted = Deleted section "{ $section }"
tables-arrange-selected = Editing: Table { $table }
tables-arrange-shape = Shape
tables-arrange-size = Size
# Round 210: the arrange panel's step buttons. The visible glyphs ("W -", "W +")
# are size indicators a merchant maps to width/height, so they stay short while
# the tooltip carries the full phrase — they are NOT duplicates of the title.
tables-legend = Legend
tables-arrange-decrease-width = Decrease Width
tables-arrange-increase-width = Increase Width
tables-arrange-decrease-height = Decrease Height
tables-arrange-increase-height = Increase Height
tables-arrange-width-short = W -
tables-arrange-height-short = H +
tables-quick-seat-walkin = Quick Seat:
tables-mark-cleaned-quick = Mark Cleaned (Available)
tables-toast-cleaned = Table { $table } is now clean and available
tables-table-joined-badge = 🔗 +T{ $joined }



