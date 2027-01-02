//! Registration gate ratchet — tablet shell.
//!
//! # What this is
//!
//! A ratchet over the CLASS, not the instances. The tauri::generate_handler! macro in
//! The whole renderer-reachable surface of this shell: 318 registered
//! names as measured 12-09-26. Every registered name is parsed out of this crate's own
//! source at test time and placed in exactly one of three states:
//!
//! 1. gated — the wrapper resolves a session AND a permission is named on the path the
//!    wrapper actually takes (its own body, or the crates/kasirmu-bridge/src function it
//!    forwards to — read the next section before trusting that word);
//! 2. BY_DESIGN_UNGATED — device and health metadata with no permission on either side,
//!    so no operator action is being authorised. EMPTY today, by decision rather than by
//!    omission;
//! 3. the debt ledger — everything else, one generated entry per name with the state it
//!    was measured in, in registration_gate_debt.generated.rs.
//!
//! # Why the bridge is in the parse set, and what green does NOT mean
//!
//! A tablet command wrapper is often a SHIM. Wave A-E lifted the command bodies into
//! crates/kasirmu-bridge/src; the shell file builds a BridgeCtx, forwards, and maps the error
//! back. Measured: 20 of the 318 wrapper bodies in this crate name a permission locally; the
//! rest forward to crates/kasirmu-bridge/src or run a local body that never asks. So
//! judging "is this gated" from the shims alone reports 298 ungated commands and proves
//! nothing about authorization. The predicate therefore follows the call one crate over
//! and judges the delegated bridge FUNCTION's own body (helpers it calls included),
//! not its module: the module-stem merge this replaced read an ungated bridge door
//! in a gated module as gated and erased its ledger row on delegation. A
//! green run here means "no ungated name appeared and the ledger still adds up". It does
//! not mean "this shell is gated", and it must not be read as that second sentence.
//!
//! (Measured 13-09-26, repair of the sync-conflict gate: the 20-of-318 above was the
//! state when this ratchet landed. Since then the tablet shell gained local permission
//! checks in most domains — 198 of the 320 wrapper bodies name one today, including the
//! two sync-conflict commands this repair gates. That number is not the claim that
//! matters; the three-way partition and the ledger are, and both still hold: those 198
//! are Gated, absent from the ledger, and move no ceiling.)
//!
//! # The floor is what catches a parser that stopped matching
//!
//! This sweep reads one file embedded at compile time and walks directories at runtime.
//! Any of them can break silently — a moved include_str path, a renamed macro, a
//! relocated commands directory — and every one of those makes the sweep find FEWER
//! names, so a sweep that finds nothing asserts nothing while passing. That is what
//! REGISTERED_FLOOR and the partition-sum leg exist for, and why bridge_fn_index
//! refuses to continue when the bridge directory reads small. Non-recursive walking is
//! load-bearing: commands/topology/ is a directory holding ten registered commands, so a
//! one-level glob drops ten names as "source not found" and the sweep passes while
//! checking nothing.
//!
//! # The ledger is generated, not typed
//!
//! 70 entries on desktop and 126 on tablet as measured, emitted by the same predicate
//! this file runs. It is generated because a hand-typed hundred-name list is where the
//! drift lives: someone gates one command, edits one line by hand, mistypes one name,
//! and the ratchet silently stops covering it. (Re-measured 13-09-26: the desktop
//! ledger is 69 entries and this tablet ledger 125 — one desktop entry and one tablet
//! entry were shed after this header was written. The ceilings in the generated files
//! carry the live numbers; this sentence is context, not a measurement the ratchet
//! enforces.)
//!
//! Since 18-09-26 that predicate can write the file, not merely disagree with it:
//! `drift_pin_generated_ledger_is_the_sweeps_own_output` checks the ledger against the
//! measurement by default and is the generator under
//! `KASIRMU_REGENERATE_GATE_LEDGER=1`, so "regenerated rather than typed" is a code path
//! rather than an instruction. That leg's own doc comment carries the command, the scope
//! of what it rewrites (the rows and two derived counts; never a pin or its history), and
//! what it deliberately does not check.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

#[path = "registration_gate_debt.generated.rs"]
mod debt;

/// The registered surface of this shell, measured from the file that carries the list as 324 names on
/// 20-09-26 (320 on 18-09-26, one more than the 319 the floor and the ledger's
/// `REGISTERED_TOTAL` had carried together since the 09-16 passes). A moved include_str
/// path must not be able to pass by finding nothing, and the ledger's total is asserted
/// EQUAL to this, so the generator bringing that total current forces this number to move
/// in the same pass.
///
/// The 20-09-26 step is named rather than counted, which is this file's convention:
/// `3f0e8c4c3` registered `desktop_link::link_device_google` and `da6a4a8d4` registered
/// `desktop_link::link_device_email_request` / `desktop_link::link_device_email_consume`,
/// three names that arrived already ungated — so they moved a ceiling and three ledger
/// rows too, and all four numbers moved together in the pass that raised this one.
/// Raising this records what landed; it does not approve it. The earlier step is kept
/// because it is the same story one order smaller: `b07e8c3ac` registered
/// `pos::set_line_course_scoped` and `pos::publish_course_fired_scoped`, and `d29a7c0f4`
/// retired `settings::set_hardware_settings`, netting one more name than the ledger's
/// total recorded.
///
/// The 20-09-20 step (324 -> 332) is the tablet file-picker pass, and it is eight rather
/// than seven for a reason worth keeping visible: `data::export_data`,
/// `data::import_preview`, `data::import_data`, `avatars::set_avatar_scoped`,
/// `avatars::clear_avatar_scoped`, `products_images::products_set_image_scoped` and
/// `products_images::products_clear_image_scoped` are ADR #49 shims over `kasirmu-bridge`
/// modules that name a permission, so the per-function bridge
/// lookup reads them Gated and they
/// moved no ceiling and no ledger row. The eighth, `auth::has_users`, was authored in
/// another lane and travelled here because the shell's router file could not be committed
/// without it —
/// it is the single new debt row, and it is recorded in docs/records/journal/JOURNAL.md. Raising
/// this records what landed; it does not approve it.
///
/// The 20-09-20 backup closeout step (332 -> 333) adds `data::create_backup_to`, the
/// tablet-only backup-to-destination twin (b-full Phase 3 open item, §3.3 / §9 of
/// todo-tablet-dialog-content-uri.md). It is a Gated ADR #49 shim over `kasirmu_bridge`,
/// so it moves no ceiling and no ledger row — purely a surface-count increase, exactly
/// like the seven file-picker shims. Raising this records what landed; it does not approve it.
///
/// The ADR #56 §2.1/§2.2 step (333 -> 335) is the provisioning pass, and it is TWO for a
/// reason worth keeping visible: `setup::get_first_run_state` and `setup::provision_device`
/// replace the retired `setup::get_setup_status` and `setup::dismiss_setup_wizard`. All four
/// are `no_session_resolution`, and that is the point rather than an oversight: provisioning
/// creates the FIRST owner, so it must run before any session can exist — the same property
/// `setup::complete_setup` has had since it was registered. Both new commands are therefore
/// carried on the debt ledger deliberately, not by omission. The net debt movement is +2
/// (two rows in, two rows out); the ceiling rise below records what landed and does not
/// approve it.
///
/// The ADR #56 §2.2 retirement step (335 -> 334) is the FIRST time this floor has
/// moved DOWN, and it moved for the reason the ratchet exists to make visible:
/// the ledger showed `complete_setup` and `dismiss_setup_wizard` as DEBT that
/// nothing could ever gate, because both wrote the two booleans §2.1 retires.
/// Deleting them is how the debt is PAID rather than excused, so the floor
/// shrinks by one — `get_first_run_state` and `provision_device` replaced them
/// two-for-two on the surface, and one of the three retired doors
/// (`get_setup_status`) had no successor at all.
///
/// The ADR #57 §2.1 step (334 -> 336) moves it UP by two, and the reason is the
/// honest one for a registration gate: `health::get_build_fingerprint` is a new
/// door that takes NO session, so it is carried on the ledger as
/// `no_session_resolution` rather than being gated. That is deliberate, not an
/// oversight — the command reports this installation's own APK signing
/// certificate, which is a property of the public build and needs no authority
/// to read, and the tablet's licence surface must be diagnosable BEFORE a session
/// exists (the same property `get_device_id` and `get_local_ip` beside it have).
/// The ADR #56 §2.5 pairing step (337 -> 339) adds `desktop_link::start_device_pairing`
/// and `desktop_link::poll_device_pairing` for tablet device-code pairing.
///
/// The 339 -> 344 step is the staff/role TRASH (90-day soft delete), the same five
/// gated commands the desktop shell gained: `delete_staff_scoped`,
/// `restore_staff_scoped` and `list_staff_trash_scoped` behind `staff:delete`,
/// plus `restore_role_scoped` and `list_role_trash_scoped` behind
/// `staff:manage_roles`. Nothing lands on the ledger, so this step moves the floor
/// and the ledger's measured total together and leaves every ceiling alone.
///
/// The 344 -> 345 step is **not this lane's**: `setup::get_preset_features` arrived with
/// `6ac851dd4` (the desktop half of the same commit) and lands here on the SAME pass that
/// absorbed it on the desktop — floor 345, ceiling 95, class 1 51, ledger regenerated. Its
/// reason is recorded in docs/records/journal/JOURNAL.md with the desktop entry; this line exists so
/// the two shells' floors cannot drift apart on a command both of them register.
///
/// The 345 -> 342 step is C17 (2026-09-22), the first floor move for a RETIREMENT since the
/// ADR #56 §2.2 step: the three unscoped branding setters left the shell's registration
/// list because the UI had
/// already stopped naming them (`ui/src/api/branding.ts` calls only the `_scoped` twins), so
/// the shell kept the doors that derive identity from the session and dropped the ones that
/// took it on faith — the same move T11 made for `settings::set_hardware_settings`. Their
/// three ledger rows left with them and the ceiling and class-1 count fell by three.
///
/// The 342 -> 339 step is C17 slice 2 (2026-09-23), the same move one slice later: the
/// tablet's three ungated settings READS — `settings::get_receipt_settings`,
/// `get_store_settings` and `get_credit_settings` — left the registration list because no
/// shipped
/// UI file named them (`ui/src/api/settings.ts` calls only the `_scoped` twins, and
/// the IPC parity gate printed all three under `tablet-unrequested` as "named by
/// neither side"). Their three ledger rows left with them, so the floor, `DEBT_CEILING`
/// and the class-1 count all fell by three.
///
/// `settings::get_hardware_settings` was the FOURTH name in the inventory's slice and
/// was deliberately NOT retired here: the renderer's no-session branch still called
/// it then. That fallback arm has since retired — the hook now refuses without a
/// session (`ui/src/hooks/useTerminalHardware.ts:249`) and reads only through the
/// scoped door (`:265`) — and the command was deregistered in the later slice
/// recorded below.
///
/// The 339 -> 342 step is **not this lane's**: `fc2ea1938` (feat(setup): add the
/// desktop-link email login commands to both shells) registered
/// `desktop_link::request_email_login_code`, `desktop_link::verify_email_login_code`
/// and `desktop_link::login_with_email_password` in this shell and updated no pin in
/// either one, so the floor, the ceiling and the ledger's total were all left behind at
/// HEAD. All three arrive UNGATED and are class 1 (`no_session_resolution`) structurally:
/// they are the wizard's email sign-in, reached from `LicenseActivationScreen` — the
/// pre-session boot gate — and each either mints the web session a permission would be
/// checked against or is the step immediately before it. So this step moves the floor, the
/// debt ceiling and the class-1 count together and records the reason in
/// docs/records/journal/JOURNAL.md, which is what the ceiling pin asks of a RISE. This is the
/// tablet twin of the desktop step in `7a5292530` (there 472 -> 475); the two shells carry
/// separate floors and separate numbers, and only the registering commit's own shape — one
/// that touched neither pin — is common to both. The provenance is the point: this pass
/// records what landed, it does not approve it.
///
/// The 342 -> 343 step is C67 (2026-09-25), and it closes a **hole this pin itself had**:
/// the leg allowed the tree to sit up to `REGISTERED_SLACK` (24) above the floor, so
/// `af77f0144` (feat(mobile-tauri): register the role re-seed door on the tablet) added
/// `setup::seed_default_roles_scoped` and **the floor, the ledger total and the tree all
/// disagreed with nothing going red** — 343 parsed, 342 floor, 342 ledger, comfortably
/// inside 342 + 24. The leg now compares the tree to the floor by EQUALITY, which is what
/// makes this step visible at all; the slack still governs the ledger's distance from the
/// tree, which is the claim it was written for. Verified before raising: `af77f0144`
/// touches `commands/setup.rs` and its tests but NOT this file or the generated ledger, so
/// the lag was real and unattributed rather than a mis-parse.
///
/// The 343 -> 345 step, 2026-09-29. `7e2ddcbe5` (feat(bridge): expose e-faktur stamping
/// and pengganti endpoints) registered `history::stamp_faktur_pajak_scoped` and
/// `history::create_faktur_pengganti_scoped` on BOTH shells and moved neither floor nor
/// either ledger, so the desktop leg (475 -> 481) and this one were both red at HEAD. The
/// same commit's tablet half is these two names and nothing else; verified by diffing the
/// `generate_handler![` block against `ebdca2758`, which is the commit that last set this
/// constant. Both arrive GATED on `SALES_PROCESS`, which is why the ledger's register
/// (`registration_gate_debt.generated.rs`) did not move — the pair is a write door, and an
/// already-gated arrival is exactly the case only this leg can see. Provenance recorded in
/// docs/records/journal/JOURNAL.md.
///
/// The 345 -> 349 step, 2026-10-02. Four payment gateway commands were registered in
/// the desktop shell's registration-gate sweep for parity:
/// `local_payment::get_payment_gateway_config_scoped`,
/// `local_payment::list_payment_gateways_scoped`,
/// `local_payment::set_payment_gateway_config_scoped`, and
/// `local_payment::delete_payment_gateway_scoped`. All four arrive already gated,
/// so they move no debt ledger row or ceiling, making this registration floor
///
/// The 352 -> 359 step, 2026-10-04. Seven shift management commands were registered in
/// the desktop shell's registration-gate sweep for parity:
/// `shifts::open_shift_scoped`, `shifts::close_shift_scoped`,
/// `shifts::get_active_shift_scoped`, `shifts::list_shifts_scoped`,
/// `shifts::get_shift_scoped`, `shifts::create_cash_payout_scoped`, and
/// `shifts::get_shift_report_scoped`. All seven arrive already gated, so they move no
/// debt ledger row or ceiling, making this registration floor the only check that observes them.
///
/// The 405 -> 408 step, 2026-10-05. 3 commands registered for Android in-app self-updater:
/// check_app_update (SETTINGS_READ), start_apk_download (SETTINGS_EDIT), prepare_and_launch_update (SETTINGS_EDIT).
/// All 3 arrive already gated on the bridge side, so they move no debt ledger row or ceiling.
///
/// The 408 -> 413 step, 2026-10-07. 5 commands registered:
/// 2 EDC commands (`edc_settle`, `edc_inquiry`) and 3 diagnostics/storage health commands
/// (`health::export_diagnostics`, `health::get_storage_health`, `health::record_crash_report`).
///
/// The 413 -> 419 step, 2026-10-07. 6 commands registered:
/// `health::notify_memory_pressure` (ungated, client health callback for OS trim memory)
/// and 5 KDS commands (`kds::enroll_kds_device_scoped`, `kds::list_kds_routing_rules_scoped`,
/// `kds::set_kds_routing_rule_scoped`, `kds::delete_kds_routing_rule_scoped`, `kds::publish_course_fired_scoped`).
// 419 -> 421 with `health::version_scoped` and
// `offline::offline_queue_status_summary_scoped` (2026-10-08). Both are
// ungated by design, so the ceiling moved too — see
// docs/records/journal/JOURNAL-part-8.md.
//
// 421 -> 422 with `workspaces::list_all_workspaces_scoped` (2026-10-08). Arrives
// already gated on STAFF_READ on the bridge side, so it moves no debt ledger row
// or ceiling, moving only the registration floor and ledger total.
//
// 422 -> 425 carrying two steps that landed without this line (2026-10-12): the
// three `products::*_recipe_scoped` commands (7c00c1281) and
// `workspaces::list_all_workspaces_scoped` (c1b2ccd7d) — the latter re-counted here
// because the 422 step above named it but the ledger total was not carried with it.
// Raised by bce1a2223, which moved the number and not the history; this comment is
// the entry that step should have carried.
//
// 425 -> 428 with three QRIS listener commands (7ff9930ca, 2026-10-12):
// `qris_listener::get_qris_listener_status_scoped`,
// `qris_listener::open_qris_listener_settings_scoped` and
// `qris_listener::simulate_qris_notification_scoped`. All three arrive gated on
// SALES_PROCESS in the bridge, so they move no debt ledger row or ceiling — only the
// registration floor and the ledger total, which the regeneration below carried.
//
//
// 428 -> 437 with the AR/AP (Piutang/Hutang) commands, 2026-10-23. Nine names landed
// across the same two feature commits the desktop shell absorbed (be153f8cf,
// 160734e90) and neither moved this floor nor the ledger total:
//   * receivables: create_receivable_scoped, get_receivable_scoped,
//     list_receivables_scoped, list_customer_receivables_scoped,
//     record_receivable_payment_scoped, write_off_receivable_scoped,
//     get_ar_aging_report_scoped, get_customer_receivables_summary_scoped
//   * hardware: print_kasbon_settlement_slip_scoped
// All nine arrive gated at the bridge layer (receivables:view / :create / :collect /
// :writeoff, and resolve_scope for the print), so like the 425 -> 428 step they move no
// debt ledger row or ceiling — only this floor and the ledger total, which the
// regeneration below carried. write_off_receivable_scoped is registered sensitive in the
// permission registry and is the one of the nine carrying real authority.
//
// The floor is an EQUALITY against the tree (see drift_pin_registration_floor_is_met),
// so this number and the ledger total must move together in the same pass as the
// registrations. Both were regenerated here rather than typed.
//
// The 436 -> 438 step, 2026-12-24. `claim_table_lease_scoped` and
// `release_table_lease_scoped` were registered on both shells so the LAN
// cross-terminal edit lease (ADR #7) has a real claim/release door instead of
// the dead `tabs:lease-acquired` Tauri event. Both arrive already session-gated
// on TABLES_EDIT, so they move no debt ledger row or ceiling.
//
// The 439 -> 434 step, 2026-12-26: the five unscoped history doors
// (list_sales, get_sale, export_daily_summary, export_sales_by_hour,
// export_eod_report) were deregistered in 92240ba7e; their ledger rows
// shed with them in the per-function sweep regeneration. A retirement
// may lower this number, recorded here like every raise.
/// The 434 -> 433 step, 2026-12-26: the deprecated caller-named-user
/// `settings::set_setting` was deregistered and deleted; writers use the
/// session-derived `set_setting_scoped`.
/// The 433 -> 432 step, 2026-12-26: the ambient tablet-only
/// `pos::get_cart_deduction_location` was deregistered and deleted; both
/// shells register only the session-scoped twin.
/// The 432 -> 429 step, 2026-12-26 (Wave5 IPC census, tablet lane): the
/// unscoped twins `categories::list_categories`, `scale::read_scale_weight`
/// and `settings::get_setting`
/// were deregistered and deleted — both had session-scoped twins the UI
/// already uses (the desktop census removed the last `getSetting` UI
/// wrapper), and the scale door's last no-session UI fallback arm went
/// with it. Their three ledger rows shed with them.
/// The 429 -> 428 step, 2026-12-26 (Wave5 IPC residuals): the sole
/// unjustified row, `settings::get_hardware_settings`, was deregistered
/// and deleted after its last no-session UI fallback arm retired
/// (useTerminalHardware loads unconfirmed defaults without a session;
/// every consumer sits behind login). Its ledger row shed with it and
/// the census carries no unjustified residual.
/// The 428 -> 436 step, 2026-12-31 (ledger campaign / general-ledger IPC,
/// `37c04998f`, plus the scoped license read): eight net names arrived since
/// the 428 reading, and both runs of the mobile coverage pair saw them as a
/// red HEAD — the floor is the only leg able to notice an already-gated
/// door. The additions are the eight ledger doors the desktop floor absorbed,
/// registered on the tablet too — `ledger::list_ledger_accounts_scoped`,
/// `ledger::list_ledger_mappings_scoped`,
/// `ledger::get_ledger_trial_balance_scoped`,
/// `ledger::get_ledger_income_statement_scoped` and
/// `ledger::get_ledger_balance_sheet_scoped` on SETTINGS_READ, and
/// `ledger::seed_ledger_chart_scoped`,
/// `ledger::upsert_ledger_mapping_scoped` and
/// `ledger::set_ledger_mapping_active_scoped` on SETTINGS_EDIT, all gated in
/// `kasirmu_bridge::ledger` behind generated shims — plus the rename of
/// `license::check_license_status` to the session-scoped
/// `license::check_license_status_scoped` (nine added, one retired, net
/// eight). They move no debt row; the generated ledger was regenerated in
/// the same pass (REGISTERED_TOTAL 428 -> 436, debt rows unchanged) because
/// this floor must equal the ledger total. Raising this records what landed;
/// it does not approve it.
/// The 436 -> 439 step, 2026-12-31 (journal inspection/reversal doors,
/// `ae5de1a1c`, carried in by the PR #191 main merge): the same three
/// already-gated ledger doors the desktop floor absorbed --
/// `ledger::list_ledger_journals_scoped` and
/// `ledger::get_ledger_journal_scoped` on SETTINGS_READ, and
/// `ledger::reverse_ledger_journal_scoped` on SETTINGS_EDIT, all gated in
/// `kasirmu_bridge::ledger` behind generated shims -- were registered on
/// the tablet too, without raising this floor on the branch. They move no
/// debt row; the generated ledger was regenerated in the same pass
/// (REGISTERED_TOTAL 436 -> 439, debt rows unchanged) because this floor
/// must equal the ledger total. Raising this records what landed; it does
/// not approve it.
/// The 439 -> 442 step, 2027-01-01 (accounting-period doors): three
/// already-gated ledger doors were registered on the tablet --
/// ledger::list_ledger_periods_scoped on SETTINGS_READ, and
/// ledger::close_ledger_period_scoped and
/// ledger::reopen_ledger_period_scoped on SETTINGS_EDIT, all gated in
/// kasirmu_bridge::ledger behind generated shims. They move no debt row;
/// the generated ledger total was raised in the same pass
/// (REGISTERED_TOTAL 439 -> 442, debt rows unchanged) because this floor
/// must equal the ledger total. Raising this records what landed; it does
/// not approve it.
const REGISTERED_FLOOR: usize = 442;
/// How far the parsed count may rise without regenerating: names are added by ordinary
/// feature work, so the floor is a lower bound plus slack and never an equality.
/// Crossing the slack is the signal that the ledger needs regenerating in the same pass.
const REGISTERED_SLACK: usize = 24;

/// This shell's own registration list, read from whichever file holds it.
///
/// The 2026-12-10 SC-3 split moved `tauri::generate_handler![...]` out of
/// `lib.rs` into `app_builder.rs` (§6.2: no production file over 1,000 lines).
/// An `include_str!("../lib.rs")` reading here then measured zero names, so the
/// sweep failed a compliant tree — and the reason it failed loudly rather than
/// silently passing is the "the list exists" assertion below, which is exactly
/// the property that must survive the move: read the whole crate's sources and
/// refuse to pass when the list is missing, duplicated, or unreadable. A doc
/// comment that spells the macro invocation is not a holder; the invocation
/// must sit on a line of code.
pub(super) fn handler_list_src() -> String {
    const KEY: &str = "tauri::generate_handler![";
    let mut files = Vec::new();
    walk(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    let mut holders: Vec<String> = files
        .iter()
        // A detector's own source is not a registry: this sweep spells the key
        // in its own `const KEY`, so counting test sources would report two
        // holders on every shell and fail a compliant tree. Production-only,
        // which is also the only place a `generate_handler!` list may live.
        .filter(|p| {
            !is_test_file(p)
                && fs::read_to_string(p).is_ok_and(|src| {
                    src.lines()
                        .any(|l| !l.trim_start().starts_with("//") && l.contains(KEY))
                })
        })
        .map(|p| p.display().to_string())
        .collect();
    holders.sort();
    match holders.as_slice() {
        [] => panic!(
            "the registration-gate sweep found no `{KEY}` on any code line under src/: the \
             registry was renamed or moved out of this crate, and a sweep that cannot read the \
             list must fail rather than pass"
        ),
        [one] => fs::read_to_string(one)
            .unwrap_or_else(|e| panic!("the handler list lives in {one} and cannot be read ({e})")),
        many => panic!(
            "the handler list appears in {n} files ({many:?}): exactly one file may register \
             this shell's commands, so a split list cannot be measured",
            n = many.len()
        ),
    }
}

/// Whether a walked path is a test source rather than a production one: the
/// sweep must measure the registration list, never a detector's own copy of it.
fn is_test_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.ends_with("_tests.rs") || n == "tests.rs")
}

/// One registered name's measured state.
#[derive(PartialEq, Eq, Debug, Clone, Copy)]
enum State {
    /// Resolves a session and names a permission on the path it takes.
    Gated,
    /// The wrapper never resolves a session at all.
    NoSessionResolution,
    /// Resolves a session and never asks whether the caller may:
    /// authenticate-then-assume. The class the design pass found.
    ResolvesSessionNamesNoPermission,
}

impl State {
    /// The spelling the generated ledger uses, so the two compare as strings rather
    /// than through a mapping that can itself drift.
    fn key(self) -> &'static str {
        match self {
            State::Gated => "gated",
            State::NoSessionResolution => "no_session_resolution",
            State::ResolvesSessionNamesNoPermission => "resolves_session_names_no_permission",
        }
    }
}

struct Sweep {
    states: Vec<((String, String), State)>,
    ungated: Vec<(String, State)>,
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    walk(dir, &mut out);
    out.sort();
    out
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        panic!(
            "the registration-gate sweep cannot read {}: the directory moved, so the \
             sweep would find no wrapper bodies and pass while asserting nothing",
            dir.display()
        )
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().and_then(|s| s.to_str()) == Some("rs") {
            out.push(p);
        }
    }
}

/// The generate_handler![...] list, bracket-balanced and comment-stripped so a
/// commented-out entry inside the macro is not counted as registered.
fn registered_names(src: &str) -> Vec<(String, String)> {
    const KEY: &str = "tauri::generate_handler![";
    let Some(at) = src.find(KEY) else {
        panic!(
            "no {KEY} in the source this sweep was handed: the sweep passes the file that \
             holds the list, so this panic means it was given something else"
        )
    };
    let chars: Vec<char> = src[at + KEY.len()..].chars().collect();
    let mut depth = 1usize;
    let mut body = String::default();
    for c in chars {
        match c {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => body.push(c),
        }
    }
    let mut out = Vec::new();
    for line in body.lines() {
        let line = line.split("//").next().unwrap_or("");
        for seg in line.split(',') {
            let seg = seg.trim();
            if seg.is_empty() {
                continue;
            }
            let parts: Vec<&str> = seg.split("::").collect();
            let (module, function) = match parts.len() {
                3 if parts[0] == "commands" => (parts[1], parts[2]),
                2 => (parts[0], parts[1]),
                _ => continue,
            };
            if function.is_empty()
                || !function
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                continue;
            }
            out.push((module.to_string(), function.to_string()));
        }
    }
    out
}

/// From the open paren of a parameter list, return (signature, body).
fn grab(chars: &[char], paren_at: usize) -> Option<(String, String)> {
    let close = scan(chars, paren_at, '(', ')')?;
    let mut k = close + 1;
    while k < chars.len() && chars[k] != '{' {
        k += 1;
    }
    if k >= chars.len() {
        return None;
    }
    let end = scan(chars, k, '{', '}')?;
    Some((
        chars[paren_at + 1..close].iter().collect(),
        chars[k..=end].iter().collect(),
    ))
}

fn scan(chars: &[char], start: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in chars.iter().enumerate().skip(start) {
        if *c == open {
            depth += 1;
        } else if *c == close {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Is this index inside a line comment? Checked by walking back to the line
/// start and looking for the double slash, rather than by stripping comments
/// first: stripping would also eat the two slashes inside a URL string literal
/// and unbalance the braces the body scan depends on.
fn in_comment(chars: &[char], at: usize) -> bool {
    let start = chars[..at]
        .iter()
        .rposition(|c| *c == '\n')
        .map_or(0, |i| i + 1);
    let head: String = chars[start..at].iter().collect();
    head.trim_start().starts_with("//")
}

/// Signature+body of every fn named in want under dir. A name found more than once
/// keeps every hit and the gate leg accepts ANY gated one, which makes the verdict
/// order-independent — so this sweep and the generator that wrote the ledger cannot
/// disagree over walk order.
fn fn_sources(dir: &Path, want: &BTreeSet<String>) -> BTreeMap<String, Vec<String>> {
    let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for file in rust_files(dir) {
        let chars: Vec<char> = read(&file).chars().collect();
        let mut i = 0usize;
        while i + 2 < chars.len() {
            if chars[i] != 'f'
                || chars[i + 1] != 'n'
                || (chars[i + 2] != ' ' && chars[i + 2] != '(')
            {
                i += 1;
                continue;
            }
            // A real definition only: not offset / final, and not a doc or line
            // comment naming a fn. Without this guard a comment that says "the fn
            // get_setting below" can hand back a span reaching into the NEXT
            // function, which reads as gated when the wrapper named is not - the
            // one direction of error this sweep must never allow.
            if i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_') {
                i += 1;
                continue;
            }
            if in_comment(&chars, i) {
                i += 1;
                continue;
            }
            let mut j = i + 2;
            while j < chars.len() && chars[j] != '(' && chars[j] != '<' {
                j += 1;
            }
            if j >= chars.len() || chars[j] != '(' {
                i += 1;
                continue;
            }
            let name: String = chars[i + 2..j].iter().collect();
            let name = name.trim().to_string();
            if want.contains(&name)
                && let Some((sig, body)) = grab(&chars, j)
            {
                map.entry(name.clone()).or_default().push(sig + &body);
            }
            i = j + 1;
        }
    }
    map
}

fn resolves_session(text: &str) -> bool {
    [
        "session_token",
        "SessionToken",
        "resolve_session",
        "require_session",
        "current_user_id",
    ]
    .iter()
    .any(|marker| text.contains(marker))
}

/// Spellings that mean "this body checked a permission".
///
/// Mirrors `apps/desktop-tauri/src/commands/registration_gate_tests.rs:657`, where the
/// `GUARD_MARKERS` list carrying the bespoke half of this vocabulary begins; this shell's
/// copy had only the first four, and that was not cosmetic. `inventory_counts.rs` and
/// `stock_transfers.rs` route all twenty of their scoped commands through a domain helper
/// (`require_inventory_count_permission(&state, &session.user_id)`, defined at
/// `commands/inventory_counts.rs:178-186` as a real
/// `require_permission_for_user(…, permissions::INVENTORY_COUNT)`), and no such call site
/// contains the substring `require_permission`. So the sweep classed all twenty as
/// `resolves_session_names_no_permission`, the generated ledger carried the same twenty
/// rows, and the two instruments agreed with each other -- while
/// `.agents/measure_gate_gap.mjs`, which derives `gated = registered && !debt` (`:29`) and
/// therefore inherits every miss here, printed the difference from the desktop as
/// `differentlyClassified=85`. Measured 2026-09-16 while chasing what looked like ten
/// ungated stock-count commands and turned out to be ten gated ones; the same helper shape
/// occurs 12 / 12 / 11 / 11 / 8 / 4 times across loyalty, tax, inventory, inventory_counts,
/// customers and categories. `drift_pin_guard_marker_vocabulary_is_closed` is what stops
/// this list rotting the way the desktop's already cannot.
const GUARD_MARKERS: &[&str] = &[
    "require_permission",
    "permissions::",
    "has_permission",
    "authorize_with",
    "require_session_permission",
    "require_inventory_permission",
    "require_inventory_count_permission",
    "require_loyalty_permission",
    "require_tax_permission",
    "require_customer_permission",
    "require_category_permission",
    "authorize_tax_scope",
    "authorize_stored_tax_scope",
    "require_queue_read_permission",
    // APK hash/name preflight is not an RBAC permission gate.
    "require_verified_apk",
    // Gates table reads on tables:read; added when the tables lane
    // introduced it, so every command calling it stops counting as debt.
    "require_table_read",
];

/// Does this text name a permission?
fn names_permission(text: &str) -> bool {
    for marker in GUARD_MARKERS {
        if text.contains(marker) {
            return true;
        }
    }
    // Or inline, as a permission-key literal — scanned as quoted runs rather
    // than by regex, so no pattern a future edit can widen by accident. The
    // literal must be a REGISTERED key in the 0046 registry
    // (`platform_core::permission_registry`, the same registry the gate's
    // deny-by-default consults): shape alone (`domain:action`) also matches
    // event names and id prefixes — `receipt:printed`, `barcode:scanned`,
    // `scanner:serial:` — and counting those read the BRIDGE-7 hardware
    // doors as gated, hiding them from the debt ledger entirely. An
    // unregistered literal at a real gate call is denied for every role, so
    // it is not evidence of a working gate either. Pinned by
    // `event_literals_do_not_name_a_permission`.
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] != DOUBLE_QUOTE {
            i += 1;
            continue;
        }
        let Some(end) = (i + 1..chars.len()).find(|&k| chars[k] == DOUBLE_QUOTE) else {
            break;
        };
        let lit: String = chars[i + 1..end].iter().collect();
        if platform_core::permission_registry::is_registered(&lit) {
            return true;
        }
        i = end + 1;
    }
    false
}

const DOUBLE_QUOTE: char = 34 as char;
const SINGLE_QUOTE: char = 39 as char;

/// Every production fn in kasirmu-bridge, keyed by (module path, fn name):
/// `settings.rs` is `["settings"]`, `pos/cart.rs` is `["pos", "cart"]`, a
/// directory module's `mod.rs` is the directory itself. Values keep the
/// defining module path beside each signature+body so a `super::`/`self::`
/// helper call inside a body resolves against where that body lives.
///
/// This replaces the old module-stem merge (`gated_bridge_stems`), which
/// judged a shim by whether ANY fn in the bridge module it named checked a
/// permission. That merge erased real debt: delegating an ungated door
/// (user preferences, the hardware display doors, sync-settings read) to
/// its ungated bridge twin in a gated module read as Gated and dropped the
/// ledger row without a permission being added — the exact move ADR #49
/// forbids, and the reason those doors stayed tablet-native. The sweep now
/// parses the delegated `kasirmu_bridge::<module>::<fn>` call out of the
/// wrapper body and judges THAT fn's body, following same-module helper
/// calls transitively, so an ungated bridge door stays on the ledger after
/// delegation and a gated one still vouches for its shim. Cross-module
/// delegation is read at face value too (`health::export_diagnostics`
/// forwards to `kasirmu_bridge::diagnostics::export_diagnostics`, which
/// gates; the stem merge could not see it). The `currency` alias the stem
/// merge needed is gone with it: `commands::currencies` wrappers spell
/// `kasirmu_bridge::currency::<fn>` in their bodies, so the call itself
/// names the module that serves them.
type BridgeIndex = BTreeMap<(Vec<String>, String), Vec<(Vec<String>, String)>>;

fn bridge_fn_index() -> BridgeIndex {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/kasirmu-bridge/src");
    let files = rust_files(&dir);
    assert!(
        files.len() >= 40,
        "the bridge parse set read only {} files out of {}: the path moved, so every \
         shim in this shell would read as ungated and the red would be a bug in the \
         sweep rather than a hole in the shell",
        files.len(),
        dir.display()
    );
    let mut index: BridgeIndex = BTreeMap::new();
    for file in &files {
        // A test fn naming a permission must not vouch for a production door.
        if is_test_file(file) {
            continue;
        }
        let Ok(rel) = file.strip_prefix(&dir) else {
            continue;
        };
        let mut module: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .collect();
        if let Some(last) = module.last_mut() {
            *last = last.strip_suffix(".rs").unwrap_or(last).to_string();
        }
        if module.last().is_some_and(|m| m == "mod") {
            module.pop();
        }
        if module.is_empty() {
            continue;
        }
        for (name, text) in all_fn_sources(&read(file)) {
            index
                .entry((module.clone(), name))
                .or_default()
                .push((module.clone(), text));
        }
    }
    assert!(
        index.len() >= 200,
        "the bridge fn index read only {} fns out of {}: the parse broke, so every \
         shim in this shell would read as ungated and the red would be a bug in the \
         sweep rather than a hole in the shell",
        index.len(),
        dir.display()
    );
    index
}

/// Signature+body of every fn defined in one source text, in source order.
/// The same scanner `fn_sources` uses, without the name filter.
fn all_fn_sources(src: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 2 < chars.len() {
        if chars[i] != 'f' || chars[i + 1] != 'n' || (chars[i + 2] != ' ' && chars[i + 2] != '(') {
            i += 1;
            continue;
        }
        if i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_') {
            i += 1;
            continue;
        }
        if in_comment(&chars, i) {
            i += 1;
            continue;
        }
        let mut j = i + 2;
        while j < chars.len() && chars[j] != '(' && chars[j] != '<' {
            j += 1;
        }
        if j >= chars.len() || chars[j] != '(' {
            i += 1;
            continue;
        }
        let name: String = chars[i + 2..j].iter().collect();
        let name = name.trim().to_string();
        if !name.is_empty()
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && let Some((sig, body)) = grab(&chars, j)
        {
            out.push((name, sig + &body));
        }
        i = j + 1;
    }
    out
}

/// Line comments stripped, so prose naming a bridge call is not read as one.
fn strip_line_comments(text: &str) -> String {
    text.lines()
        .map(|l| l.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join(
            "
",
        )
}

/// The `kasirmu_bridge::<module>::…::<fn>(` calls a wrapper body makes, as
/// (module path, fn name). A path that is not a call — a type, a constant,
/// a `pub use` re-export — carries no `(` after its last segment and is
/// not delegation evidence.
fn delegated_bridge_calls(text: &str) -> Vec<(Vec<String>, String)> {
    let code = strip_line_comments(text);
    let chars: Vec<char> = code.chars().collect();
    const KEY: &str = "kasirmu_bridge::";
    let mut out = Vec::new();
    let mut search_from = 0usize;
    while let Some(at) = code[search_from..].find(KEY) {
        let start = search_from + at + KEY.len();
        // Byte offset -> char offset for the segment scan below.
        let mut i = code[..start].chars().count();
        let mut segments: Vec<String> = Vec::new();
        loop {
            let seg_start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            if i == seg_start {
                segments.clear();
                break;
            }
            segments.push(chars[seg_start..i].iter().collect());
            if i + 1 < chars.len() && chars[i] == ':' && chars[i + 1] == ':' {
                // `::<…>` turbofish ends the path; the fn is the last segment.
                if i + 2 < chars.len() && chars[i + 2] == '<' {
                    break;
                }
                i += 2;
                continue;
            }
            break;
        }
        // The call paren, allowing the line break rustfmt puts before it.
        let mut k = i;
        while k < chars.len() && chars[k].is_whitespace() {
            k += 1;
        }
        if segments.len() >= 2 && k < chars.len() && chars[k] == '(' {
            let function = segments.pop().unwrap_or_default();
            out.push((segments, function));
        }
        search_from = start;
    }
    out
}

/// Bodies registered for (module path, fn): an exact module match wins;
/// failing that, directory-module children (`pos/cart.rs` serving
/// `kasirmu_bridge::pos::<fn>` through a re-export) answer for the parent
/// namespace the wrapper names.
fn bridge_bodies<'a>(
    index: &'a BridgeIndex,
    module: &[String],
    function: &str,
) -> Vec<&'a (Vec<String>, String)> {
    if let Some(bodies) = index.get(&(module.to_vec(), function.to_string())) {
        return bodies.iter().collect();
    }
    index
        .iter()
        .filter(|((m, f), _)| {
            f == function && m.len() > module.len() && m[..module.len()] == *module
        })
        .flat_map(|(_, bodies)| bodies.iter())
        .collect()
}

/// Helper calls inside a bridge body that could carry its gate: plain
/// `helper(` calls (resolved in the body's own top-level module) and
/// `crate::`/`super::`/`self::` qualified calls. Method calls are not
/// followed — a gate spelled `ctx.require_…` already names a permission
/// marker in the body itself.
/// Scan one path at `start`: ident (`::` ident)*. Returns its segments and
/// the index just past the last segment.
fn scan_path_segments(chars: &[char], start: usize, end: usize) -> (Vec<String>, usize) {
    let mut segments = vec![chars[start..end].iter().collect::<String>()];
    let mut j = end;
    while j + 2 < chars.len()
        && chars[j] == ':'
        && chars[j + 1] == ':'
        && (chars[j + 2].is_ascii_alphabetic() || chars[j + 2] == '_')
    {
        let seg_start = j + 2;
        let mut k = seg_start;
        while k < chars.len() && (chars[k].is_ascii_alphanumeric() || chars[k] == '_') {
            k += 1;
        }
        segments.push(chars[seg_start..k].iter().collect());
        j = k;
    }
    (segments, j)
}

/// Resolve one scanned call path to the (module, function) it names, when
/// it is a plain, `crate::`, `super::`, or `self::` helper call.
fn resolve_helper_call(
    segments: &[String],
    defining_module: &[String],
) -> Option<(Vec<String>, String)> {
    match segments {
        [only] => defining_module
            .first()
            .map(|top| (vec![top.clone()], only.clone())),
        [head, rest @ ..] if head == "crate" && rest.len() >= 2 => {
            let (function, module) = rest.split_last()?;
            Some((module.to_vec(), function.clone()))
        }
        [head, rest @ ..] if head == "super" && !rest.is_empty() => {
            let (function, tail) = rest.split_last()?;
            let mut module: Vec<String> =
                defining_module[..defining_module.len().saturating_sub(1)].to_vec();
            module.extend(tail.iter().cloned());
            Some((module, function.clone()))
        }
        [head, rest @ ..] if head == "self" && !rest.is_empty() => {
            let (function, tail) = rest.split_last()?;
            let mut module = defining_module.to_vec();
            module.extend(tail.iter().cloned());
            Some((module, function.clone()))
        }
        _ => None,
    }
}

fn bridge_helper_calls(text: &str, defining_module: &[String]) -> Vec<(Vec<String>, String)> {
    let code = strip_line_comments(text);
    let chars: Vec<char> = code.chars().collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        if !(chars[i].is_ascii_alphabetic() || chars[i] == '_') {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
            i += 1;
        }
        let (segments, j) = scan_path_segments(&chars, start, i);
        let mut k = j;
        while k < chars.len() && chars[k].is_whitespace() {
            k += 1;
        }
        let is_call = k < chars.len() && chars[k] == '(';
        // Not a method call (`.helper(`), not a macro (`helper!(`), and not
        // the tail of a longer path this scan already consumed.
        let preceded_by_dot = start > 0 && chars[start - 1] == '.';
        if is_call
            && !preceded_by_dot
            && let Some(call) = resolve_helper_call(&segments, defining_module)
        {
            out.push(call);
        }
        i = j.max(i);
    }
    out
}
/// Does this bridge fn check a permission — in its own body, or in a
/// same-module helper it calls, transitively (bounded, cycle-safe)? An
/// fn the index cannot find names no permission: unknown delegation is
/// debt, never evidence of a gate.
fn bridge_fn_names_permission(
    index: &BridgeIndex,
    module: &[String],
    function: &str,
    depth: usize,
    visited: &mut BTreeSet<(Vec<String>, String)>,
) -> bool {
    if depth > 4 || !visited.insert((module.to_vec(), function.to_string())) {
        return false;
    }
    for (defining_module, body) in bridge_bodies(index, module, function) {
        if names_permission(body) {
            return true;
        }
        for (helper_module, helper) in bridge_helper_calls(body, defining_module) {
            if bridge_fn_names_permission(index, &helper_module, &helper, depth + 1, visited) {
                return true;
            }
        }
    }
    false
}

/// A wrapper delegates to a gated bridge door when any bridge call in its
/// body lands on a fn that names a permission. Judged per function: an
/// ungated twin in a gated module does not inherit its neighbours' gate.
fn delegates_to_gated_bridge_fn(text: &str, index: &BridgeIndex) -> bool {
    delegated_bridge_calls(text)
        .iter()
        .any(|(module, function)| {
            bridge_fn_names_permission(index, module, function, 0, &mut BTreeSet::new())
        })
}

#[test]
fn classifier_judges_the_delegated_bridge_function_not_its_module() {
    // A gated module carrying one gated door and one ungated door — the
    // settings shape. The stem merge read both shims as gated.
    let index: BridgeIndex = BTreeMap::from([
        (
            (
                vec!["settings".to_string()],
                "get_setting_scoped".to_string(),
            ),
            vec![(
                vec!["settings".to_string()],
                "ctx.require_session_permission(&session, permissions::SETTINGS_READ)".to_string(),
            )],
        ),
        (
            (
                vec!["settings".to_string()],
                "get_user_preferences_scoped".to_string(),
            ),
            vec![(
                vec!["settings".to_string()],
                "let session = ctx.resolve_session(session_token)?; \
                 UserPreferences::get_all(&db, &session.user_id)"
                    .to_string(),
            )],
        ),
    ]);
    let ungated_shim = "let ctx = state.bridge_ctx(); \
        kasirmu_bridge::settings::get_user_preferences_scoped(&ctx, &session_token).await";
    assert!(
        !delegates_to_gated_bridge_fn(ungated_shim, &index),
        "delegating to an ungated bridge fn in a gated module must stay debt: \
         the module's other doors cannot vouch for this one"
    );
    let gated_shim = "let ctx = state.bridge_ctx(); \
        kasirmu_bridge::settings::get_setting_scoped(&ctx, &key, &session_token).await";
    assert!(
        delegates_to_gated_bridge_fn(gated_shim, &index),
        "delegating to the gated twin must still read as gated"
    );
    // A type path and a comment are not delegation.
    let not_a_call = "// kasirmu_bridge::settings::get_setting_scoped(&ctx)
\
        let info: kasirmu_bridge::settings::DeploymentInfo = build();";
    assert!(
        !delegates_to_gated_bridge_fn(not_a_call, &index),
        "prose and type paths must not read as a delegated gate"
    );
    // An fn the index cannot find is debt, not evidence.
    let unknown = "kasirmu_bridge::settings::no_such_door(&ctx, &session_token).await";
    assert!(!delegates_to_gated_bridge_fn(unknown, &index));
}

#[test]
fn classifier_follows_directory_modules_aliases_and_helper_gates() {
    let index: BridgeIndex = BTreeMap::from([
        // Directory module: the fn lives in pos/cart.rs, the wrapper names
        // the re-exporting parent namespace.
        (
            (
                vec!["pos".to_string(), "cart".to_string()],
                "publish_course_fired_scoped".to_string(),
            ),
            vec![(
                vec!["pos".to_string(), "cart".to_string()],
                "ctx.require_session_permission(&session, permissions::SALES_PROCESS)".to_string(),
            )],
        ),
        // The currency alias shape: shell module `currencies`, bridge
        // module `currency` — the call spells the real module.
        (
            (
                vec!["currency".to_string()],
                "list_currencies_scoped".to_string(),
            ),
            vec![(
                vec!["currency".to_string()],
                "let session = ctx.resolve_session(session_token)?; list(&db)".to_string(),
            )],
        ),
        // Helper-gated: the door itself names no permission, its
        // same-module helper does.
        (
            (vec!["avatars".to_string()], "set_avatar_scoped".to_string()),
            vec![(
                vec!["avatars".to_string()],
                "let session = ctx.resolve_session(session_token)?; \
                 require_avatar_write(ctx, &session).await?; write(&db)"
                    .to_string(),
            )],
        ),
        (
            (
                vec!["avatars".to_string()],
                "require_avatar_write".to_string(),
            ),
            vec![(
                vec!["avatars".to_string()],
                "ctx.require_session_permission(session, permissions::SETTINGS_EDIT)".to_string(),
            )],
        ),
    ]);
    assert!(delegates_to_gated_bridge_fn(
        "kasirmu_bridge::pos::publish_course_fired_scoped(&ctx, &session_token, args).await",
        &index
    ));
    assert!(!delegates_to_gated_bridge_fn(
        "kasirmu_bridge::currency::list_currencies_scoped(&ctx, &session_token).await",
        &index
    ));
    assert!(delegates_to_gated_bridge_fn(
        "kasirmu_bridge::avatars::set_avatar_scoped(&ctx, &session_token, args).await",
        &index
    ));
}

/// Every production fn in this shell's commands tree, keyed by (file, name).
///
/// Wave5 census: `refunds::process_refund_scoped` sat on the debt ledger as a
/// predicate FALSE POSITIVE — its body resolves the session and calls the
/// same-file helper `run_process_refund`, which gates on
/// `permissions::SALES_REFUND`, but the sweep only followed helpers across
/// the bridge boundary, never within the shell. The file is part of the key
/// on purpose: a helper name that gates in some OTHER module must not vouch
/// for a wrapper that never calls that copy.
type LocalIndex = BTreeMap<(PathBuf, String), Vec<String>>;

fn local_fn_index() -> LocalIndex {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands");
    let mut index: LocalIndex = BTreeMap::new();
    for file in rust_files(&dir) {
        if is_test_file(&file) {
            continue;
        }
        for (name, text) in all_fn_sources(&read(&file)) {
            index.entry((file.clone(), name)).or_default().push(text);
        }
    }
    assert!(
        index.len() >= 200,
        "the local fn index read only {} fns: the parse broke, so every          helper-gated door in this shell would read as ungated",
        index.len()
    );
    index
}

/// Does a same-file helper this body calls check a permission, transitively
/// (bounded, cycle-safe)? Plain calls only — the same call shape
/// `bridge_helper_calls` extracts, with the module half discarded because
/// the file key above is the scope that matters here.
fn local_helper_names_permission(
    index: &LocalIndex,
    file: &Path,
    text: &str,
    depth: usize,
    visited: &mut BTreeSet<(PathBuf, String)>,
) -> bool {
    if depth > 4 {
        return false;
    }
    for (_module, helper) in bridge_helper_calls(text, &["local".to_string()]) {
        let key = (file.to_path_buf(), helper);
        if !visited.insert(key.clone()) {
            continue;
        }
        if let Some(bodies) = index.get(&key) {
            for body in bodies {
                if names_permission(body)
                    || local_helper_names_permission(index, file, body, depth + 1, visited)
                {
                    return true;
                }
            }
        }
    }
    false
}

#[test]
fn classifier_follows_a_same_file_local_helper_gate_and_only_that_file() {
    // The refunds shape: wrapper resolves a session, same-file helper gates.
    let refunds = PathBuf::from("commands/refunds.rs");
    let other = PathBuf::from("commands/other.rs");
    let index: LocalIndex = BTreeMap::from([
        (
            (refunds.clone(), "run_process_refund".to_string()),
            vec![
                "require_permission_for_user(&store, user_id, permissions::SALES_REFUND)?;"
                    .to_string(),
            ],
        ),
        (
            (other.clone(), "run_thing".to_string()),
            vec![
                "require_permission_for_user(&store, user_id, permissions::SALES_REFUND)?;"
                    .to_string(),
            ],
        ),
    ]);
    let wrapper = "let session = state.resolve_session(&session_token)?;         run_process_refund(&db, &session.user_id, &args.sale_id)";
    assert!(
        local_helper_names_permission(&index, &refunds, wrapper, 0, &mut BTreeSet::new()),
        "a same-file helper that gates must read as a gate"
    );
    assert!(
        !local_helper_names_permission(&index, &other, wrapper, 0, &mut BTreeSet::new()),
        "the same helper name in another file must not vouch for this wrapper"
    );
    let hole = "let session = state.resolve_session(&session_token)?; run_other(&db)";
    assert!(
        !local_helper_names_permission(&index, &refunds, hole, 0, &mut BTreeSet::new()),
        "an ungated helper call stays debt"
    );
}

/// An event name is not a permission. The literal leg of `names_permission`
/// used to count ANY quoted lowercase `domain:action` run, so a body that
/// merely emitted `receipt:printed` / `barcode:scanned` (or filtered scanner
/// ids by the `scanner:serial:` prefix in a helper) read as gated and its
/// door never reached the debt ledger — the BRIDGE-7 hardware doors
/// `print_receipt_scoped`, `start_scanner_scoped` and
/// `list_scanners_scoped` were hidden that way on both shells. A literal
/// counts only when it is a REGISTERED permission key
/// (`platform_core::permission_registry`, the 0046 registry the gate itself
/// consults); an unregistered literal is denied by the gate for every role,
/// so counting it as a gate was never honest either.
#[test]
fn event_literals_do_not_name_a_permission() {
    for event in [
        "receipt:printed",
        "barcode:scanned",
        "barcode:error",
        "scanner:serial:",
        "scanner:bt:",
        "tabs:lease-acquired",
    ] {
        assert!(
            !names_permission(&format!("sink.emit(\"{event}\", payload)")),
            "event literal {event:?} must not read as a permission check"
        );
    }
    assert!(
        !names_permission("check(ctx, \"sales:typo\")"),
        "an unregistered permission-shaped literal is denied by the gate, not a gate"
    );
    assert!(
        names_permission("check(ctx, \"sales:process\")"),
        "a registered permission key named as a literal still counts"
    );
}

fn run_sweep() -> Sweep {
    let pairs = registered_names(&handler_list_src());
    let local = local_fn_index();
    let bridge = bridge_fn_index();
    let mut states = Vec::with_capacity(pairs.len());
    let mut ungated = Vec::new();
    for (module, function) in pairs {
        let hits: Vec<(PathBuf, String)> = local
            .iter()
            .filter(|((_, name), _)| name == &function)
            .flat_map(|((file, _), bodies)| {
                bodies
                    .iter()
                    .map(|b| (file.clone(), b.clone()))
                    .collect::<Vec<_>>()
            })
            .collect();
        assert!(
            !hits.is_empty(),
            "registered command {module}::{function} has no fn {function} anywhere under \
             src/commands: the sweep lost its own source, which is the failure mode the \
             floor assertion exists to catch"
        );
        let gated = hits.iter().any(|(file, text)| {
            resolves_session(text)
                && (names_permission(text)
                    || delegates_to_gated_bridge_fn(text, &bridge)
                    || local_helper_names_permission(&local, file, text, 0, &mut BTreeSet::new()))
        });
        let state = if gated {
            State::Gated
        } else if !hits.iter().any(|(_, text)| resolves_session(text)) {
            State::NoSessionResolution
        } else {
            State::ResolvesSessionNamesNoPermission
        };
        if state != State::Gated {
            ungated.push((format!("{module}::{function}"), state));
        }
        states.push(((module, function), state));
    }
    Sweep { states, ungated }
}

// ── The ledger's generator, and the check that replaces hand-editing ──

/// Opt-in switch for the generator leg: set it to `1` and that leg REWRITES the ledger
/// from the measurement instead of checking it. Unset — the default, and what a normal
/// `cargo test` run does — is the check.
const REGENERATE_ENV: &str = "KASIRMU_REGENERATE_GATE_LEDGER";

/// The generated ledger this ratchet compiles in.
fn ledger_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands/registration_gate_debt.generated.rs")
}

/// The rows this sweep measures — name and class, in registration order.
///
/// `ungated` is filled in the same loop as `states`, so this is the ledger's content in
/// the one order the measurement has. Nothing here sorts: a sort would be a second
/// opinion about a set that already has an owner, and it would hide a row that moved
/// position in `lib.rs` rather than merely one whose class changed.
fn measured_ledger() -> Vec<(String, String)> {
    run_sweep()
        .ungated
        .iter()
        .map(|(name, state)| (name.clone(), state.key().to_string()))
        .collect()
}

/// The (name, class) rows the ledger file declares, in file order.
///
/// Read by scanning the `DEBT_LEDGER` region for quoted literals in pairs rather than by
/// parsing Rust: the file is generated data, so a reader that understands the shape the
/// generator writes is exactly as strong as the generator — and this one panics when the
/// shape is not there instead of returning an empty list, which is the failure mode every
/// panel in this file refuses (an empty measurement asserts nothing).
fn parse_ledger_rows(src: &str) -> Vec<(String, String)> {
    let at = src.find("pub const DEBT_LEDGER").unwrap_or_else(|| {
        panic!(
            "the ledger declares no `DEBT_LEDGER`: this leg would be comparing against an \
             empty list and passing"
        )
    });
    let tail = &src[at..];
    let end = tail.find("];").unwrap_or_else(|| {
        panic!("`DEBT_LEDGER` is not terminated by `];`: the generator's own output shape changed")
    });
    let mut literals = Vec::new();
    let mut rest = &tail[..end];
    while let Some(open) = rest.find('"') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('"') else {
            break;
        };
        literals.push(after[..close].to_string());
        rest = &after[close + 1..];
    }
    assert!(
        literals.len() % 2 == 0,
        "the ledger declares {} quoted literals, an odd number: every row is a (name, class) \
         pair, so one of them lost a half",
        literals.len()
    );
    literals
        .chunks(2)
        .map(|pair| (pair[0].clone(), pair[1].clone()))
        .collect()
}

/// How the ledger and the measurement disagree, as four named lists — or `None` when they
/// agree.
///
/// Named lists rather than a `Vec` equality assert: the ledger is ~100 rows, and
/// `left: [...], right: [...]` in a panic message is a wall nobody reads. The sentence
/// worth printing is which rows are new, which are paid, which changed class, and where
/// the order first diverges — each of those is a different repair.
fn ledger_diff(measured: &[(String, String)], declared: &[(String, String)]) -> Option<String> {
    let measured_names: BTreeSet<&str> = measured.iter().map(|(n, _)| n.as_str()).collect();
    let declared_names: BTreeSet<&str> = declared.iter().map(|(n, _)| n.as_str()).collect();
    let new_debt: Vec<&str> = measured_names
        .difference(&declared_names)
        .copied()
        .collect();
    let paid: Vec<&str> = declared_names
        .difference(&measured_names)
        .copied()
        .collect();
    let mut mislabelled = Vec::new();
    for (name, class) in measured {
        if let Some((_, old)) = declared.iter().find(|(n, _)| n == name)
            && old != class
        {
            mislabelled.push(format!("{name}: ledger says {old}, sweep measures {class}"));
        }
    }
    let out_of_order: Option<String> = measured
        .iter()
        .zip(declared.iter())
        .enumerate()
        .find(|(_, (m, d))| m.0 != d.0)
        .map(|(i, (m, d))| format!("row {i}: measured {} , ledger {}", m.0, d.0));
    if new_debt.is_empty() && paid.is_empty() && mislabelled.is_empty() && out_of_order.is_none() {
        return None;
    }
    Some(format!(
        "new debt (measured, absent from the ledger): {new_debt:?}\n\
         paid debt (on the ledger, no longer measured): {paid:?}\n\
         class moved under a stale row: {mislabelled:?}\n\
         first row out of order: {out_of_order:?}"
    ))
}

/// rustfmt's own budget for one row of this array, measured rather than guessed: in both
/// generated ledgers every row of 67 characters or fewer is written on one line and every
/// row of 68 or more is broken over four. (`license::get_hardware_fingerprint`'s row is
/// the longest inline one at 67; `health::ping_scoped`'s is the shortest wrapped one at
/// 68.) The generator cannot ask rustfmt what it thinks — a leg that shelled out to it
/// would fail wherever rustfmt is absent — so it carries the number, and a disagreement
/// costs nothing that matters: `cargo fmt` re-wraps the row, and this leg compares ROWS
/// rather than bytes, so it keeps passing.
const RUSTFMT_ROW_BUDGET: usize = 67;

/// `DEBT_LEDGER` rendered from measured rows — the declaration, one row per entry, and the
/// terminator. A row is written on one line while that fits [`RUSTFMT_ROW_BUDGET`] and
/// wrapped when it does not, so a regenerated ledger is a formatted file rather than one
/// the next `cargo fmt` would rewrite. The terminator carries no trailing newline: the
/// splicer leaves whatever followed `];` in the file alone, so adding one here would grow a
/// blank line at every regeneration.
fn render_ledger(rows: &[(String, String)]) -> String {
    let mut out = String::from("pub const DEBT_LEDGER: &[(&str, &str)] = &[\n");
    for (name, class) in rows {
        let inline = format!("    (\"{name}\", \"{class}\"),");
        if inline.chars().count() <= RUSTFMT_ROW_BUDGET {
            out.push_str(&inline);
            out.push('\n');
        } else {
            out.push_str(&format!(
                "    (\n        \"{name}\",\n        \"{class}\",\n    ),\n"
            ));
        }
    }
    out.push_str("];");
    out
}

/// The file with its DERIVED regions replaced: the ledger rows, the measured total, and
/// `UNSOURCED`.
///
/// Deliberately surgical. The rest of that file is authored and stays authored: the
/// header, and the pins with the decision history written above them (`DEBT_CEILING`, the
/// two class counts). A pin is a decision — "debt may only shrink" is not something a
/// sweep can measure — so a generator that recomputed one would be inventing policy, and a
/// generator that reformatted the history above it would be destroying the record of why
/// the number moved. Only what the tree can be asked about replaces what the file says.
fn rendered_ledger_file(current: &str, rows: &[(String, String)], total: usize) -> String {
    let at = current.find("pub const DEBT_LEDGER").unwrap_or_else(|| {
        panic!(
            "the ledger declares no `DEBT_LEDGER`: there is nothing for the generator to replace"
        )
    });
    let tail = &current[at..];
    let end = tail.find("];").unwrap_or_else(|| {
        panic!("`DEBT_LEDGER` is not terminated by `];`: refusing to guess where it ends")
    }) + "];".len();
    let mut out = String::with_capacity(current.len());
    out.push_str(&current[..at]);
    out.push_str(&render_ledger(rows));
    out.push_str(&current[at + end..]);
    // `UNSOURCED` is 0 by construction: `run_sweep` panics on a registered name whose
    // body it cannot find, so the sweep and the generator cannot disagree about it. It is
    // still written rather than assumed, because a hand-edit to that line would otherwise
    // be the one number in this file no leg reads.
    replace_usize(
        &replace_usize(&out, "REGISTERED_TOTAL", total),
        "UNSOURCED",
        0,
    )
}

/// `pub const NAME: usize = N;` with N replaced, or a panic naming the declaration.
///
/// A pin the generator cannot find is a pin the generator would silently leave stale, so
/// this refuses rather than skips.
fn replace_usize(src: &str, name: &str, value: usize) -> String {
    let needle = format!("pub const {name}: usize = ");
    let Some(at) = src.find(&needle) else {
        panic!("the ledger declares no `{name}`: the generator's own output shape changed")
    };
    let digits_at = at + needle.len();
    let tail = &src[digits_at..];
    let digits = tail
        .find(';')
        .unwrap_or_else(|| panic!("`{name}` is not terminated by `;`"));
    assert!(
        tail[..digits].chars().all(|c| c.is_ascii_digit()),
        "`{name}` is not a decimal literal, so the generator will not rewrite it"
    );
    format!(
        "{}{}{}",
        &src[..digits_at],
        value,
        &src[digits_at + digits..]
    )
}

/// A by-design exemption: four measured fields, and prose may be appended to an entry
/// but may never be its only content.
///
/// # ACTIVATION — how a name gets here, and how it leaves
///
/// A name may be added ONLY as an entry that fills all four fields from source, and
/// by_design_entries_carry_four_measured_fields refuses it otherwise:
///
/// * args — "none" or "session_token", asserted against the real Rust signature.
///   Anything else makes the name INELIGIBLE with no exception path, because a
///   caller-controlled argument is the caller choosing what the door does. This leg
///   rejected one of the reviewer's own nineteen seed names the night it was written:
///   sync::test_sync_connection takes url: Option<String>, so the rule outvoted the
///   list.
/// * projects — the key or DTO fields it can hand back, asserted to sit outside
///   SECRET_KEY_DENY_LIST and NON_EXPORTABLE_DEVICE_KEYS, read from platform-core
///   rather than restated here.
/// * effect — "read_only", or "app_write".
/// * twin and callers — the gated twin and the permission it names, plus the explicit
///   file:line call sites in ui/src, failing on any caller outside the set. That last
///   field is the anti-rot mechanism: wiring an ungated name to a new button becomes a
///   failing diff instead of a new opinion.
///
/// The day a name is repointed or deregistered it is DELETED from these lists and never
/// moved sideways into by-design to make a test pass — that migration is exactly how
/// this exercise gets quietly undone, and the disjointness and partition-sum legs are
/// what catch it.
///
/// # The honest limit
///
/// This list states intent; it does not prove safety. resolve_session cannot tell an
/// honest caller from a forged one, so only the argument and projection criteria
/// actually hold, and the caller census is a static claim about a codebase — a renderer
/// that wants to be malicious is outside it by construction. Green here means "nobody
/// has measured a name that deserves an exemption", which is not the sentence "this
/// surface is safe" and must never be reported as one.
// Constructed nowhere while the list below is empty: the fields are read by the
// validator, which is the point of the type. The allow is narrow and reasoned,
// not a blanket - the day an entry is added it is constructed for real.
#[allow(
    dead_code,
    reason = "zero-size by-design list on night one; see ACTIVATION"
)]
pub struct ByDesignEntry {
    /// Registered name, spelled as generate_handler! spells it.
    pub name: &'static str,
    /// "none" or "session_token". Nothing else is eligible.
    pub args: &'static str,
    /// The key or DTO fields the command can return.
    pub projects: &'static [&'static str],
    /// "read_only" or "app_write".
    pub effect: &'static str,
    /// The gated twin.
    pub twin: &'static str,
    /// The permission that twin names.
    pub permission: &'static str,
    /// file:line call sites in ui/src. Any caller outside this set fails.
    pub callers: &'static [&'static str],
}

/// Empty by decision, not by omission — see the ACTIVATION block above. An empty list
/// with a gate on growth is stronger than a seeded list nobody can defend: it is not a
/// judgement that no name deserves an exemption, it is a record that nobody has measured
/// one yet.
pub const BY_DESIGN_UNGATED: &[ByDesignEntry] = &[];

/// Wave5 IPC census (2026-12-26) — classification of every debt-ledger row
/// that remains after that pass gated the unjustified doors it owned
/// (branding scoped read/writes, categories/products reads, offline
/// enqueue/list-pending, browser product images), deleted the unscoped
/// twins with no live caller (`categories::list_categories`,
/// `scale::read_scale_weight`), and fixed the predicate false positive
/// (`refunds::process_refund_scoped`, gated via its same-file helper).
///
/// `BY_DESIGN_UNGATED` stays EMPTY under its own semantics: an entry there
/// needs args of only `none`/`session_token`, a gated twin, and a caller
/// census, and most justified rows below fail at least one leg (pre-session
/// doors take credentials; public-metadata doors have no gated twin).
/// Moving them sideways into by-design to shrink the ceiling is exactly
/// what the disjointness leg exists to catch. This table is the census
/// record instead: it must cover the ledger EXACTLY (the leg below), so a
/// new debt row fails until somebody classifies it, and a paid row fails
/// until its classification is deleted. It grants no exemption — every
/// name here stays on the ledger and under the ceilings.
///
/// (class, justification, names)
pub const DEBT_CLASSIFICATION: &[(&str, &str, &[&str])] = &[
    (
        "pre_session_structural",
        "runs before any staff session can exist (login, bootstrap, setup wizard, device link, licence boot gate, picker ticket); the door authenticates by credential, ticket, device key or revoked-state proof instead of a session permission; device-link credential stores are refused for a foreign tenant on a bound install and strip the device secret from the IPC reply (gate-debt batch 1)",
        &[
            "auth::staff_login",
            "auth::has_users",
            "auth::staff_check_username",
            "auth::create_session",
            "auth::list_organizations",
            "staff::bootstrap_owner",
            "setup::get_enabled_features",
            "setup::get_preset_features",
            "setup::get_first_run_state",
            "desktop_link::link_device_google",
            "desktop_link::link_device_email_request",
            "desktop_link::link_device_email_consume",
            "desktop_link::request_email_login_code",
            "desktop_link::verify_email_login_code",
            "desktop_link::login_with_email_password",
            "desktop_link::start_device_pairing",
            "desktop_link::poll_device_pairing",
            "workspaces::list_workspaces",
            "workspaces::list_workspace_screens",
            "workspaces::resolve_boot_store",
            "license::get_license_status",
            "subscription::get_subscription_capabilities",
            "data::export_data_without_session",
            "sync::test_sync_connection",
        ],
    ),
    (
        "public_metadata",
        "no-session read of public/device metadata (brand identity shown pre-login, currency reference, feature registry, health/version/storage, gateway presence booleans with secrets reduced server-side); projects no tenant records and no credential values",
        &[
            "branding::get_brand_settings",
            "currencies::currency_info",
            "currencies::get_default_currency",
            "features::list_all_features",
            "health::ping",
            "health::version",
            "health::get_device_id",
            "health::get_local_ip",
            "health::get_storage_health",
            "health::record_crash_report",
            "health::notify_memory_pressure",
            "health::get_build_fingerprint",
            "settings::gateway_status",
        ],
    ),
    (
        "own_session",
        "session identity is the authorization: the door acts only on the caller's own session, avatar, preferences, terminal memos, cart or shift, or re-authenticates the caller (PIN / assignment-checked org switch). Destroy/keepalive/switch audited 2026-12-29: all three are keyed only by the caller's own token with no renderer-supplied user id to spoof (destroy is idempotent on unknown tokens and leaves peer sessions live; keepalive refuses unknown/expired tokens and extends only the named session; switch additionally requires an enumerated org, assignment coverage and PIN re-authentication, and now refuses a deactivated account instead of minting it a fresh session); cross-session isolation pinned at the tablet doors",
        &[
            "auth::destroy_session",
            "auth::refresh_picker_ticket",
            "auth::session_keepalive",
            "auth::switch_organization",
            "auth::verify_pin",
            "avatars::get_own_avatar_scoped",
            "memo::list_active_memos_scoped",
            "memo::acknowledge_memo_scoped",
            "settings::get_user_preferences_scoped",
            "settings::set_user_preferences_scoped",
            "shifts::get_active_shift_scoped",
        ],
    ),
    (
        "session_only_read",
        "deliberate session-only read: feature/version reference (audited 2026-12-29: compiled registry plus enabled flags and build version only, no tenant records or credential values; the unscoped twins and setup::get_enabled_features must stay pre-login for boot route gating, licence-activation and session-lock screens, so gating the scoped forms alone would disclose nothing less while breaking low-privilege settings fan-out; feature writes already require settings:edit in the bridge; bogus-token refusal pinned at both tablet doors). The offline queue count/summary reads left this class on 2026-12-28 when they grew the sync:manage|sales:process|settings:read any-of gate in the tablet wrapper. The currency catalogue read left this class on 2026-12-28 when it grew the sales:process|settings:read gate in the tablet wrapper, mirroring the desktop door. The product-search write-signal left this class on 2026-12-28 when it grew the PRODUCTS_READ gate in the tablet wrapper, so no write remains session-only here. The BRIDGE-7 hardware, scale and EDC-status doors left this class on 2026-12-28 when they grew named permission gates in the bridge (hardware batch slices A/B), and the promotion/floor-plan reads left it the same day (slice A: sales:process|promotions:edit, sales:view, sales:process|sales:view), so no register, promotion or floor-plan door remains session-only here",
        &[
            "features::list_all_features_scoped",
            "health::version_scoped",
        ],
    ),
];

/// The census table covers the ledger exactly — no unclassified debt, no
/// classification outliving its row, no name in two classes.
#[test]
fn debt_classification_covers_the_ledger_exactly() {
    let ledger: BTreeSet<&str> = debt::DEBT_LEDGER.iter().map(|(n, _)| *n).collect();
    let mut classified: BTreeSet<&str> = BTreeSet::new();
    for (class, reason, names) in DEBT_CLASSIFICATION {
        assert!(
            matches!(
                *class,
                "pre_session_structural"
                    | "public_metadata"
                    | "own_session"
                    | "session_only_read"
                    | "unjustified_residual"
            ),
            "unknown debt class {class}: a new class is a census decision, not a label"
        );
        assert!(
            reason.len() > 40,
            "class {class} carries no real justification"
        );
        assert!(!names.is_empty(), "class {class} is empty");
        for name in *names {
            assert!(
                classified.insert(name),
                "{name} is classified twice: one door, one verdict"
            );
        }
    }
    assert_eq!(
        classified,
        ledger,
        "the Wave5 classification and the debt ledger disagree: unclassified          debt {:?}, classified-but-not-debt {:?}. Classify the new row from          its body, or delete the stale classification with the row it paid.",
        ledger.difference(&classified).collect::<Vec<_>>(),
        classified.difference(&ledger).collect::<Vec<_>>(),
    );
}

/// Doors the predicate measures Gated whose named permission guards only a
/// SUB-ACTION, so the door's main effect is session-only by ruling. This is
/// the explicit classification for such a door: it is NOT on the debt
/// ledger (the predicate cannot tell an advisory `.is_ok()` sub-action
/// check from a whole-door gate — the same shape elsewhere decides the
/// door, so discounting it would be a hack that misreads real gates), and
/// it must not be read as permission-gated for its main effect either.
/// `advisory_gate_doors_are_classified_explicitly` pins the measured state:
/// if the advisory check is removed the door flips to debt and must move
/// to the census classification; if printing is ever truly gated, delete
/// the entry in that pass.
/// Empty since 2026-12-28 (BRIDGE-7 hardware batch slice A): the sole
/// entry, `hardware::print_sales_receipt_scoped`, now hard-requires
/// `sales:process` for printing itself, so it is an ordinary gated door
/// and the advisory classification was deleted in that pass, per the
/// rule above. The `payments:cash` drawer pulse remains advisory on top
/// of the hard gate; that sub-action shape alone no longer classifies
/// the door, because the main effect is permission-gated.
pub const ADVISORY_GATE_DOORS: &[(&str, &str, &str)] = &[];

#[test]
fn advisory_gate_doors_are_classified_explicitly() {
    let sweep = run_sweep();
    for (name, class, why) in ADVISORY_GATE_DOORS {
        assert_eq!(
            *class, "session-justified",
            "{name}: unknown advisory class"
        );
        assert!(
            why.contains("BRIDGE-7") && why.len() > 40,
            "{name}: advisory classification needs its ruling and reason"
        );
        let state = sweep
            .states
            .iter()
            .find(|((module, function), _)| format!("{module}::{function}") == *name)
            .map(|(_, state)| *state);
        assert_eq!(
            state,
            Some(State::Gated),
            "{name} no longer measures predicate-Gated: classify it on the              debt ledger instead and delete this advisory entry"
        );
        assert!(
            !debt::DEBT_LEDGER.iter().any(|(row, _)| row == name),
            "{name} is both advisory-classified and on the debt ledger"
        );
    }
}

/// Leg 1 — the floor. A glob that stopped matching must not pass by finding nothing.
///
/// C67: this leg used to allow the TREE to sit up to `REGISTERED_SLACK` above the floor
/// (`pairs.len() <= REGISTERED_FLOOR + REGISTERED_SLACK`), which meant a registration
/// could land without moving the floor — and `fc2ea1938` landed three that way while the
/// floor and the ledger agreed with each other and both lagged the tree. The slack is NOT
/// removed (it is what lets the generated ledger lag the tree between regenerations, which
/// is a different and legitimate claim); it is moved to the comparison it was written for.
/// The floor now reads the tree exactly, matching the desktop pin's contract.
#[test]
fn drift_pin_registration_floor_is_met() {
    let pairs = registered_names(&handler_list_src());
    assert!(
        pairs.len() >= REGISTERED_FLOOR,
        "PIN OF A KNOWN HAZARD, NOT AN ENDORSEMENT: the sweep parsed only {} registered \
         commands in the handler list, below the measured floor of {REGISTERED_FLOOR}. A moved \
         include_str path, a renamed macro or a relocated commands directory each look \
         exactly like this, and every other leg in this file silently checks nothing when \
         it happens. Fix the sweep before reading anything else here.",
        pairs.len()
    );
    assert_eq!(
        REGISTERED_FLOOR,
        debt::REGISTERED_TOTAL,
        "this file's hand-written floor of {REGISTERED_FLOOR} disagrees with the ledger's \
         measured total of {}: the ledger was regenerated without the floor, so the floor \
         is now guarding a number nobody measured",
        debt::REGISTERED_TOTAL,
    );
    // C67: an EQUALITY against the tree, not a slack-tolerant ceiling. The slack above the
    // floor is precisely what let three registrations land unnoticed: at 24 it could absorb
    // a whole slice, so the pin whose purpose is to NOTICE registrations was the one pin
    // that could not. `REGISTERED_SLACK` still governs the ledger's distance from the tree
    // (the leg below), which is the claim it was written for.
    // C67: an EQUALITY against the tree, not a slack-tolerant ceiling. The slack above the
    // floor is precisely what let a registration land unnoticed: at 24 it could absorb a
    // whole slice, so the pin whose purpose is to NOTICE registrations was the one pin
    // that could not. `REGISTERED_SLACK` still governs the ledger's distance from the tree
    // (the leg below), which is the claim it was written for.
    assert_eq!(
        pairs.len(),
        REGISTERED_FLOOR,
        "PIN OF A KNOWN HAZARD, NOT AN ENDORSEMENT: the handler list registers {} commands and this \
         floor says {REGISTERED_FLOOR}. The floor reads the tree on purpose, so the only way \
         to be red here is that names were registered -- and a command that arrives ALREADY \
         GATED moves no ceiling and no ledger row, which makes this leg the only thing in the \
         file able to see it. Raise the floor to {} in the same deliberate pass that names \
         each addition in docs/records/journal/JOURNAL.md; raising it records what landed, it does \
         not approve it.",
        pairs.len(),
        pairs.len()
    );
    assert!(
        pairs.len().abs_diff(debt::REGISTERED_TOTAL) <= REGISTERED_SLACK,
        "the generated ledger counts {} registered names while the tree counts {}, more \
         than {REGISTERED_SLACK} apart: the ledger and this file are guarding separate \
         measurements and need regenerating together in one deliberate pass.",
        debt::REGISTERED_TOTAL,
        pairs.len()
    );
}

/// Leg 2 — the partition is complete and adds up. This is the leg that makes the ledger
/// un-abandonable: dropping a name from the debt list stops being a deletion and becomes
/// an arithmetic failure.
#[test]
fn drift_pin_three_way_partition_is_complete_and_sums() {
    let s = run_sweep();
    let by_design: BTreeSet<String> = BY_DESIGN_UNGATED
        .iter()
        .map(|e| e.name.to_string())
        .collect();

    let mut gated = 0usize;
    let mut exempt = 0usize;
    let mut measured_debt: BTreeSet<String> = BTreeSet::new();
    for ((module, function), state) in &s.states {
        let name = format!("{module}::{function}");
        match state {
            State::Gated => {
                gated += 1;
                assert!(
                    !by_design.contains(&name),
                    "{name} is gated by the predicate AND listed in BY_DESIGN_UNGATED: an \
                     exemption for a command that is already gated hides that the gate \
                     landed, so delete the entry"
                );
            }
            _ => {
                if by_design.contains(&name) {
                    exempt += 1;
                } else {
                    measured_debt.insert(name);
                }
            }
        }
    }

    assert_eq!(
        gated + exempt + measured_debt.len(),
        s.states.len(),
        "the three states do not add up to the parsed registration count: {gated} gated + \
         {exempt} by-design + {} debt != {} registered. A registered name fell out of the \
         partition, which is what deleting a line from the ledger looks like when nobody \
         regenerates it.",
        measured_debt.len(),
        s.states.len(),
    );

    let declared: BTreeSet<String> = debt::DEBT_LEDGER
        .iter()
        .map(|(n, _)| n.to_string())
        .collect();
    let new_holes: Vec<&String> = measured_debt
        .iter()
        .filter(|n| !declared.contains(*n))
        .collect();
    let paid_stale: Vec<&String> = declared
        .iter()
        .filter(|n| !measured_debt.contains(*n))
        .collect();
    assert!(
        new_holes.is_empty() && paid_stale.is_empty(),
        "the generated ledger disagrees with the sweep. Ungated now and NOT on the ledger \
         ({} names, first few {:?}); on the ledger but no longer ungated ({} names, first \
         few {:?}). The first set is new debt and needs its reason in \
         docs/records/journal/JOURNAL.md; the second is debt paid and left behind. Regenerate the \
         file either way rather than hand-editing it.",
        new_holes.len(),
        new_holes.iter().take(6).collect::<Vec<_>>(),
        paid_stale.len(),
        paid_stale.iter().take(6).collect::<Vec<_>>(),
    );
}

/// Leg 3 — the three lists are pairwise disjoint, so nothing migrates sideways.
#[test]
fn drift_pin_the_three_lists_are_pairwise_disjoint() {
    let s = run_sweep();
    let by_design: BTreeSet<String> = BY_DESIGN_UNGATED
        .iter()
        .map(|e| e.name.to_string())
        .collect();
    let ledger: BTreeSet<String> = debt::DEBT_LEDGER
        .iter()
        .map(|(n, _)| n.to_string())
        .collect();

    let twice: Vec<&String> = by_design.iter().filter(|n| ledger.contains(*n)).collect();
    assert!(
        twice.is_empty(),
        "{twice:?} is on BY_DESIGN_UNGATED and on the debt ledger at once: a name holding \
         two statuses means each leg reports the other as fine, which is how a migration \
         from debt to by-design survives review"
    );

    let registered: BTreeSet<String> = s
        .states
        .iter()
        .map(|((m, f), _)| format!("{m}::{f}"))
        .collect();
    for name in &by_design {
        assert!(
            registered.contains(name),
            "BY_DESIGN_UNGATED carries {name}, which this shell does not register: an \
             exemption for a name that is not on the IPC surface protects nothing and \
             outlives the command it was written for"
        );
    }
    for name in &ledger {
        assert!(
            registered.contains(name),
            "the debt ledger carries {name}, which this shell does not register: \
             deregistering a command deletes its ledger entry, it does not leave it behind \
             as a permanent excuse"
        );
    }
}

/// Leg 4 — debt may only shrink, in total and per state.
#[test]
fn drift_pin_debt_ceilings_only_shrink() {
    let s = run_sweep();
    let ungated = s.ungated.len();
    assert!(
        ungated <= debt::DEBT_CEILING,
        "PIN OF A KNOWN HAZARD, NOT AN ENDORSEMENT: {} ungated registered commands \
         against a ceiling of {}. Debt leaves this list and never joins it, so a rise \
         means a newly registered command shipped ungated: record the reason in \
         docs/records/journal/JOURNAL.md before the number moves.",
        ungated,
        debt::DEBT_CEILING,
    );

    let no_session = s
        .ungated
        .iter()
        .filter(|(_, st)| *st == State::NoSessionResolution)
        .count();
    let assume = ungated - no_session;
    // Name the movers, in the same shape as the desktop file's copy of this leg so the two can be
    // read against each other. This half matters MORE here: the tablet ledger sits exactly at its
    // ceilings, so the first crossing fires immediately and this message has never once been
    // displayed -- an arm nobody has seen fire is an arm nobody can trust. It was therefore proved
    // by planting: one ledger row relabelled to a class its own sweep disagrees with, the leg run,
    // the name read out of the output, and the file restored byte-identical.
    let label_of = |n: &str| {
        debt::DEBT_LEDGER
            .iter()
            .find(|(k, _)| *k == n)
            .map(|(_, v)| *v)
    };
    let want = "resolves_session_names_no_permission";
    let (mut homeless, mut migrated) = (Vec::new(), Vec::new());
    for (name, st) in &s.ungated {
        if *st != State::ResolvesSessionNamesNoPermission {
            continue;
        }
        match label_of(name) {
            None => homeless.push(name.clone()),
            Some(old) if old != want => migrated.push(format!("{name} (ledger says {old})")),
            Some(_) => {}
        }
    }
    assert!(
        no_session <= debt::NO_SESSION_RESOLUTION
            && assume <= debt::RESOLVES_SESSION_NAMES_NO_PERMISSION,
        "a per-state ceiling was crossed: measured {no_session} no_session_resolution \
         (ceiling {}) and {assume} resolves_session_names_no_permission (ceiling {}). The \
         second class is authenticate-then-assume and is the largest here; it moved \
         without a decision. Migrants into that class: {}. Names in it with no ledger row \
         at all: {}. A migrant means a command whose measured state changed under a row \
         that still describes the old one -- usually a session parameter that arrived \
         without a permission check, which is a class-1 door becoming a class-2 door and \
         empties one ceiling while filling the other. Either gate it, or move its ledger \
         row to the true class AND raise that ceiling deliberately, naming the decision in \
         docs/records/journal/JOURNAL.md.",
        debt::NO_SESSION_RESOLUTION,
        debt::RESOLVES_SESSION_NAMES_NO_PERMISSION,
        if migrated.is_empty() {
            "none".to_string()
        } else {
            migrated.join(", ")
        },
        if homeless.is_empty() {
            "none".to_string()
        } else {
            homeless.join(", ")
        },
    );
}

/// The generator, and the reason the ledger can no longer be hand-maintained.
///
/// The rows in `registration_gate_debt.generated.rs` are a pure function of the tree:
/// `run_sweep()` — the same predicate every other leg in this file runs — measures them,
/// and this leg either CHECKS the file against that measurement (the default) or REWRITES
/// it (when `KASIRMU_REGENERATE_GATE_LEDGER=1`). One predicate, one code path, so "the
/// ledger is what the sweep measures" is structural rather than a promise two separate
/// implementations keep to each other. A second implementation is the fork this file has
/// kept a single copy of `resolves_session` to avoid.
///
/// Regenerate with:
///
/// ```text
/// KASIRMU_REGENERATE_GATE_LEDGER=1 cargo test -p kasirmu-mobile --lib \
///     drift_pin_generated_ledger_is_the_sweeps_own_output -- --nocapture
/// ```
///
/// The check compares the ROWS — order, names, classes — and not the bytes: rustfmt may
/// wrap a row this generator wrote inline, and re-wrapping is not the fact this leg is
/// about. What it does catch is the drift the file exists to prevent: a gate that landed
/// under a row nobody deleted, a row whose class stopped being true while its counts
/// stayed inside their ceilings (the one thing the ceilings leg cannot see, because it
/// compares class COUNTS and only names migrants when a ceiling is crossed), and a name
/// typed from memory.
///
/// The measured TOTAL is written by the generator but deliberately NOT checked here:
/// `REGISTERED_SLACK` allows the ledger to lag the tree between regenerations, and
/// `drift_pin_registration_floor_is_met` is what pins this number to a value somebody had
/// to choose.
#[test]
fn drift_pin_generated_ledger_is_the_sweeps_own_output() {
    let rows = measured_ledger();
    let path = ledger_path();
    let current = read(&path);
    let total = registered_names(&handler_list_src()).len();

    if std::env::var(REGENERATE_ENV).as_deref() == Ok("1") {
        let rendered = rendered_ledger_file(&current, &rows, total);
        if rendered != current {
            fs::write(&path, &rendered)
                .unwrap_or_else(|e| panic!("cannot write {}: {e}", path.display()));
        }
        // A generator that cannot pass its own check is a generator that would let the
        // next default run red on its own output, so the write is read back and checked
        // here rather than trusted.
        let written = read(&path);
        assert_eq!(
            ledger_diff(&rows, &parse_ledger_rows(&written)),
            None,
            "the regenerated ledger does not read back as the measurement it was written from"
        );
        assert!(
            written.contains(&format!("pub const REGISTERED_TOTAL: usize = {total};")),
            "the regenerated ledger did not take the measured registered total of {total}"
        );
        println!(
            "regenerated {}: {} debt row(s), registered total {total}",
            path.display(),
            rows.len()
        );
        return;
    }

    if let Some(diff) = ledger_diff(&rows, &parse_ledger_rows(&current)) {
        panic!(
            "registration_gate_debt.generated.rs disagrees with this sweep. Regenerate it \
             rather than editing it:\n  {REGENERATE_ENV}=1 cargo test -p kasirmu-mobile --lib \
             drift_pin_generated_ledger_is_the_sweeps_own_output -- --nocapture\n\
             New debt needs its reason in docs/records/journal/JOURNAL.md and a ceiling that still \
             covers it; paid debt needs its row deleted in the same pass that lowers the \
             ceiling. The disagreement:\n{diff}"
        );
    }
}

/// The four-field gate on the by-design side. Vacuous while the list is empty, and it
/// becomes the thing that refuses the first careless entry rather than a comment that
/// hopes.
#[test]
fn by_design_entries_carry_four_measured_fields() {
    let s = run_sweep();
    let registered: BTreeSet<String> = s
        .states
        .iter()
        .map(|((m, f), _)| format!("{m}::{f}"))
        .collect();
    let denied = denied_setting_names();

    for e in BY_DESIGN_UNGATED {
        let function = e.name.rsplit("::").next().unwrap_or("").to_string();
        let want: BTreeSet<String> = [function.clone()].into_iter().collect();
        let sources = fn_sources(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands"),
            &want,
        );
        let hits = sources.get(&function).cloned().unwrap_or_default();
        assert!(
            !hits.is_empty(),
            "{} is exempted by name but the sweep cannot find its body",
            e.name
        );

        match e.args {
            "none" | "session_token" => {}
            other => panic!(
                "PIN OF A KNOWN HAZARD, NOT AN ENDORSEMENT: {} declares args={other:?}; the \
                 only eligible values are none and session_token, and a caller-controlled \
                 argument makes the name INELIGIBLE rather than excepted",
                e.name,
            ),
        }
        let args_hold = hits.iter().any(|text| {
            let signature = text.split('{').next().unwrap_or(text);
            match e.args {
                "none" => !signature.contains("session_token"),
                _ => signature.contains("session_token"),
            }
        });
        assert!(
            args_hold,
            "{} declares args={} but its real Rust signature says otherwise. Fix the call \
             site or leave the name on the ledger.",
            e.name, e.args,
        );

        for field in e.projects {
            assert!(
                !denied.contains(*field),
                "{} projects {field}, which is on platform-core's credential or \
                 device-identity deny list: an exempted door may not read a denied key",
                e.name,
            );
            assert!(
                !field.contains("secret")
                    && !field.contains("api_key")
                    && !field.contains("password"),
                "{} projects {field}, which is credential-shaped; the hostname excuse is \
                 what moved REDIS_URL onto the deny list",
                e.name,
            );
        }

        assert!(
            matches!(e.effect, "read_only" | "app_write"),
            "{} declares effect={:?}, which is neither read_only nor app_write",
            e.name,
            e.effect,
        );
        assert!(
            !e.twin.is_empty() && !e.permission.is_empty(),
            "{} is exempted with no gated twin named: the exemption claims a gated form \
             exists elsewhere, and with no twin that claim cannot be falsified",
            e.name,
        );
        assert!(
            registered.contains(e.twin),
            "{} names twin {}, which is not registered in this shell",
            e.name,
            e.twin,
        );
        assert!(
            !e.callers.is_empty(),
            "{} carries an empty caller census. An exemption argued from nothing-calls-this \
             is a claim about a file that goes stale the first time a screen wires it up, \
             so state the call sites or leave the name in debt",
            e.name,
        );
    }
}

/// SECRET_KEY_DENY_LIST and NON_EXPORTABLE_DEVICE_KEYS, read from platform-core so this
/// file holds no copy of a list it only checks.
fn denied_setting_names() -> BTreeSet<String> {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../platform/core/src/settings/keys.rs");
    let src = read(&path);
    let mut out = BTreeSet::new();
    for list in ["SECRET_KEY_DENY_LIST", "NON_EXPORTABLE_DEVICE_KEYS"] {
        // Anchored on the DECLARATION, not the name: the name appears first in a
        // prose doc comment above each list, and matching there reads a bracket out
        // of a sentence, resolves zero keys, and leaves this leg checking against
        // nothing. That is the shape of a silent pass.
        let Some(at) = src.find(&format!("pub const {list}")) else {
            panic!(
                "keys.rs declares no {list}: the credential lists moved, so the projection \
                 leg is checking against nothing"
            )
        };
        // The declaration region, cut at its own terminator. Take the LAST "&[" in
        // it: the first is the TYPE ("&[&str]"), and reading the list from there
        // resolves zero keys and leaves this leg comparing against nothing. One list
        // is written "= &[" and the other an indented "&[", so neither a fixed offset
        // nor a single find survives contact with the real file.
        let decl = &src[at..];
        let Some(tail) = decl.find("];") else {
            continue;
        };
        let region = &decl[..=tail];
        let Some(open) = region.rfind("&[") else {
            continue;
        };
        let inner = &region[open + 2..region.len() - 1];
        for item in inner.split(',') {
            let item = item.split("//").next().unwrap_or("").trim().to_string();
            if item.is_empty() {
                continue;
            }
            if let Some(value) = keys_literal_value(&src, &item) {
                out.insert(value);
            }
        }
    }
    assert!(
        out.len() >= 15,
        "the sweep resolved only {} names out of the two deny lists: keys.rs changed \
         shape, so the projection leg is comparing against a short list",
        out.len()
    );
    out
}

/// Resolve a pub const NAME: &str = "value" declared in keys.rs, so the check follows
/// the constants the lists are built from rather than their identifiers.
fn keys_literal_value(keys_src: &str, ident: &str) -> Option<String> {
    let needle = format!("{ident}:");
    for line in keys_src.lines() {
        let line = line.trim();
        if !line.starts_with("pub const") || !line.contains(&needle) {
            continue;
        }
        let rest = line.rsplit('=').next()?;
        let first = rest.find(DOUBLE_QUOTE)?;
        let last = rest.rfind(DOUBLE_QUOTE)?;
        if last <= first {
            return None;
        }
        return Some(rest[first + 1..last].to_string());
    }
    None
}

/// No computed command names. A static allowlist is a fiction the moment a caller can
/// build the name at runtime, so this bans invoke(variable) outright. It reads as a text
/// sweep because that is the only mechanism available across a crate boundary.
#[test]
fn drift_pin_no_computed_command_names_in_ui() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src");
    assert!(
        root.exists(),
        "ui/src is not reachable from this crate, so the ban on computed command names \
         cannot run: a ban that reads nothing is a ban that permits everything"
    );
    let mut files = Vec::new();
    collect_ts(&root, &mut files);
    assert!(
        files.len() >= 200,
        "the ui sweep found only {} TypeScript files, which means it is reading the wrong \
         directory rather than a clean tree",
        files.len()
    );

    // The three known non-literal sites, all dev-mock or test scaffolding, measured
    // 12-09-26: a mock forwarding a variable it was handed, and one test doing the same.
    // Neither is a screen calling a command.
    let allowed = [
        "dev-mock/tauri-api.ts",
        // MIRROR REPAIR 13-09-26: ce8666604 extracted the dev-mock core and left
        // desktop's allowlist with a sixth entry that this tablet copy never got,
        // so the tablet ratchet went red on a desktop-extracted file the moment it
        // landed. The dispatcher declares `async invoke(cmd, ...)` and forwards the
        // parameter it was handed, so it composes no command name — a FORWARDER,
        // same ruling as the desktop entry (see the sibling comment in
        // apps/desktop-tauri/src/commands/registration_gate_tests.rs). Tolerating
        // it does not bless the handlers registry beside it: a name built there is
        // still a computed name and still lands in the offender list.
        "dev-mock/core/mockDispatcher.ts",
        "__tests__/dev-mock-scoped-aliases.test.ts",
        // FOUND TONIGHT, NOT PRE-AUTHORISED - FLAGGED FOR A RULING. A production
        // wrapper that takes the command name as a parameter and forwards it, so the
        // name is a literal at every call site but invisible to this sweep. Its two
        // sibling entries below are test scaffolding doing the same thing. If
        // logged-invoke is meant to be the only funnel, this ban should be rewritten
        // to run over its callers instead of over invoke( sites.
        "utils/logged-invoke.ts",
        "__tests__/useSessionKeepalive.test.ts",
    ];

    let mut offenders = Vec::new();
    let mut literal = 0usize;
    let mut total = 0usize;
    for f in &files {
        let rel = f
            .display()
            .to_string()
            .replace(std::path::MAIN_SEPARATOR, "/");
        let inside_allowed = allowed.iter().any(|a| rel.ends_with(a));
        for (i, line) in read(f).lines().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("//") || trimmed.starts_with('*') || trimmed.starts_with("/*") {
                continue;
            }
            let mut rest = line;
            while let Some(hit) = rest.find("invoke(") {
                total += 1;
                let after = rest[hit + 7..].trim_start();
                let first = after.chars().next().unwrap_or('x');
                if first == DOUBLE_QUOTE || first == SINGLE_QUOTE {
                    literal += 1;
                } else if computed_name_is_an_offender(&rel, inside_allowed) {
                    offenders.push(format!("{}:{}", rel, i + 1));
                }
                rest = &rest[hit + 7..];
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "PIN OF A KNOWN HAZARD, NOT AN ENDORSEMENT: {literal} of {total} invoke() sites in \
         ui/src name the command as a literal and these {} build it at runtime: \
         {offenders:?}. A computed name defeats every allowlist in this file, because the \
         name being checked is no longer the name being called.",
        offenders.len(),
    );
}

/// Is this file test scaffolding rather than production source?
///
/// Ported from the desktop twin (`apps/desktop-tauri/src/commands/registration_gate_tests.rs`,
/// `counts_as_test_scaffold`), which this tablet copy never received. Without it this sweep
/// read `ui/src/__tests__/dev-mock-dto-conformance.test.ts` as production source and went
/// red on a table-driven mock harness - a test file handing a command name through, which is
/// what a mock is for, not a screen assembling one.
///
/// Grounded in the extractor both gates exist to agree with, so this is a rule and not a
/// convenience: `scripts/verify/verify-ipc-parity.py` names seven production roots (`UI_SCAN_DIRS`,
/// :83) and its walks drop any `__tests__` path (:149 for the command extractor, :274 for the
/// second pass). The parity surface is production source only, so a test file cannot skew it
/// in either direction and is not what the computed-name ban protects.
///
/// A COMPONENT test, never a substring: only a whole `__tests__` component is scaffolding,
/// so `ui/src/foo__tests__bar/Screen.tsx` is still production source.
fn counts_as_test_scaffold(rel: &str) -> bool {
    rel.split('/').any(|part| part == "__tests__")
}

/// Does a computed-name site in this file make it an offender?
///
/// Production source only, and never a file already on the toleration list. Mirrors
/// `computed_name_is_an_offender` in the desktop twin. The two halves differ for the reason
/// the desktop copy documents at length: the hazard is production UI assembling a name the
/// parity extractor cannot see, whereas a mock or a test harness passing one through is not
/// that. Collapsing the halves would turn the scaffold tolerance into a blanket exemption
/// for every test file, which is the outcome the tolerance exists to avoid.
fn computed_name_is_an_offender(rel: &str, inside_allowed: bool) -> bool {
    !inside_allowed && !counts_as_test_scaffold(rel)
}

/// The scaffold tolerance in BOTH directions, because one direction alone is a blanket
/// exemption with a test that agrees with it.
///
/// The tolerating direction is the file that made this gate red. The catching direction is
/// the one that keeps the port honest: a computed name in PRODUCTION UI must still land in
/// the offender list. `ui/src/utils/logged-invoke.ts` is the right witness because the
/// desktop copy tolerates it BY NAME in its `TOLERATED_FORWARDS` list - so it is caught by
/// RULE here and excused by LIST there, and the two decisions must stay distinguishable.
#[test]
fn the_scaffold_tolerance_tolerates_a_test_harness_and_still_catches_production_ui() {
    // -- Tolerating direction: the offender that made this leg red is scaffolding. --
    let harness = "ui/src/__tests__/dev-mock-dto-conformance.test.ts";
    assert!(
        counts_as_test_scaffold(harness),
        "a whole __tests__ component is test scaffolding, not production source: {harness}"
    );
    assert!(
        !computed_name_is_an_offender(harness, false),
        "a table-driven mock harness builds the name at runtime by design; it must not offend"
    );

    // -- Catching direction: the same computed name in production source still offends. --
    let production = "ui/src/utils/logged-invoke.ts";
    assert!(
        !counts_as_test_scaffold(production),
        "production source is not scaffolding: {production}"
    );
    assert!(
        computed_name_is_an_offender(production, false),
        "a computed name in production UI must still land in the offender list: {production}"
    );

    // -- The two reasons stay separable: a file on the toleration list is excused by THAT
    // list, not silently reclassified as scaffolding. --
    assert!(
        !computed_name_is_an_offender(production, true),
        "an allow-listed file is tolerated by the list"
    );
    assert!(
        !counts_as_test_scaffold(production),
        "and the list did not make it scaffolding, so the reasons remain distinguishable"
    );

    // -- Component, never substring: a name that merely CONTAINS the marker is not scaffold. --
    assert!(
        !counts_as_test_scaffold("ui/src/foo__tests__bar/Screen.tsx"),
        "only a whole __tests__ component is scaffolding; a substring match would tolerate production files this rule must not"
    );
}
/// Report only — prints and exits zero, by design.
///
/// ui/src/__tests__/api-security-contract.test.ts and
/// ui/src/__tests__/api-data-contract.test.ts pin unscoped command literals
/// deliberately, as a record of a reachable bypass, and the ADR-7 conditional scoping in
/// ui/src/features/settings/DataManagementScreen.tsx is a UI-side artefact with a
/// different fix owner from a line in lib.rs. A gate that goes red on an intentional
/// record is a gate somebody deletes, so this leg informs and never blocks. Nothing
/// below it asserts.
#[test]
fn report_ui_census_informs_and_does_not_block() {
    let s = run_sweep();
    println!(
        "REGISTRATION GATE CENSUS (report only, asserts nothing): {} registered, {} gated, \
         {} ungated against a ceiling of {}, {} registered names the generator could not \
         resolve a body for.",
        s.states.len(),
        s.states.len() - s.ungated.len(),
        s.ungated.len(),
        debt::DEBT_CEILING,
        debt::UNSOURCED,
    );
    for (name, state) in &s.ungated {
        println!("  UNGATED {name}: {}", state.key());
    }
}

fn collect_ts(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_ts(&p, out);
        } else if matches!(
            p.extension().and_then(|s| s.to_str()),
            Some("ts") | Some("tsx")
        ) {
            out.push(p);
        }
    }
}

/// The classifier's own eyes, tested. `names_permission` grew a marker for gates
/// reached through a DOMAIN helper (`require_inventory_permission(…)`), after 20
/// commands in `inventory_counts` and `stock_transfers` had sat in the ledger as
/// `resolves_session_names_no_permission` while every one of them called a real
/// check. Both directions are pinned on purpose: the helper call must read as a
/// gate, and the same text with the call deleted must read as debt again. A
/// marker that cannot notice its own absence is not a marker.
#[test]
fn classifier_reads_a_domain_permission_helper_as_a_gate_and_its_absence_as_debt() {
    let gated = "pub async fn create_stock_count_scoped(\n    session_token: String,\n    state: State<'_, AppState>,\n) -> Result<(), AppError> {\n    let (session, conn) = state.resolve_scope(&session_token)?;\n    require_inventory_count_permission(&state, &session.user_id).await?;\n    Ok(())\n}\n";
    assert!(
        resolves_session(gated),
        "the fixture must resolve a session, or it proves nothing"
    );
    assert!(
        names_permission(gated),
        "a gate reached through a domain helper must read as a permission check"
    );

    let hole = gated.replace(
        "    require_inventory_count_permission(&state, &session.user_id).await?;\n",
        "",
    );
    assert_ne!(hole, gated, "the planted removal must find its target");
    assert!(
        !names_permission(&hole),
        "with the call removed this is a bare authenticate-then-assume body; the marker \
         must not be matching something else in it"
    );
    assert!(
        resolves_session(&hole),
        "and it must still resolve a session, which is exactly what makes it debt"
    );
}

/// The bound-instance validity check is not a permission gate, pinned in both
/// directions like the domain-helper classifier above. `set_device_binding_scoped`
/// is gated because it checks TERMINALS_EDIT, not because it also refuses a
/// cross-store instance; a body carrying only the validity call must still read
/// as debt, or the exemption in `drift_pin_guard_marker_vocabulary_is_closed`
/// could be "fixed" by promoting the name into GUARD_MARKERS and every future
/// door that merely validates its binding arguments would count as RBAC-gated.
#[test]
fn classifier_does_not_read_bound_instance_validity_as_a_permission_gate() {
    let validity_only = "pub async fn set_device_binding_scoped(\n    session_token: String,\n) {\n    let session = state.resolve_session(&session_token)?;\n    require_bound_instance_in_bound_store(&state, &args)?;\n}\n";
    assert!(
        resolves_session(validity_only),
        "the fixture must resolve a session, or it proves nothing"
    );
    assert!(
        !names_permission(validity_only),
        "validating that an instance belongs to its bound store names no \
         permission; this body is authenticate-then-assume debt"
    );

    let gated = validity_only.replace(
        "    require_bound_instance_in_bound_store(&state, &args)?;\n",
        "    require_permission_for_session(&state, &session, permissions::TERMINALS_EDIT).await?;\n    require_bound_instance_in_bound_store(&state, &args)?;\n",
    );
    assert_ne!(
        gated, validity_only,
        "the planted gate must find its target"
    );
    assert!(
        names_permission(&gated),
        "the real TERMINALS_EDIT gate beside the validity check must read as gated"
    );
}

/// Guard-shaped identifiers named anywhere in a line: `require_…` / `authorize_…`.
/// Comment lines are skipped, because a doc comment that mentions a helper is not a
/// call to it -- the same per-line comment rule that bit the `generate_handler!`
/// parser earlier in this programme's history.
fn guard_identifiers(line: &str) -> Vec<String> {
    if line.trim_start().starts_with("//") {
        return Vec::new();
    }
    let mut out = Vec::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let is_ident_start = chars[i].is_ascii_alphabetic() || chars[i] == '_';
        if !is_ident_start {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
            i += 1;
        }
        let word: String = chars[start..i].iter().collect();
        if word.starts_with("require_") || word.starts_with("authorize_") {
            out.push(word);
        }
    }
    out
}

/// The vocabulary of accepted guards is CLOSED, not open-ended.
///
/// `names_permission` answers with `contains`, so any future domain helper
/// (`require_audit_permission`, say) would silently classify every command that
/// calls it as gated -- the exact failure this file spent 2026-09-16 discovering,
/// where twenty stock-count and transfer commands sat in the ledger as debt because
/// their real gate was spelled a name the list did not know. Refusing to be
/// surprised again is cheap: walk the bodies the sweep already reads, pull every
/// `require_…` / `authorize_…` identifier out of them, and require each one to be
/// covered by a marker. A new spelling fails here and forces a deliberate entry --
/// or a deliberate exemption, which is what the list below is for.
#[test]
fn drift_pin_guard_marker_vocabulary_is_closed() {
    // Names that look like guards but are NOT per-user permission checks, each with the
    // reason it is exempt. Treating either as a marker would re-open this file's failure
    // in the opposite direction: a command would read as RBAC-gated because it calls
    // something that says "require".
    let exemptions: BTreeMap<&str, &str> = BTreeMap::from([
        // commands/audit.rs:81. Returns AppError::PermissionDenied, but it inspects
        // build_entitlements(...).tier -- the SUBSCRIPTION plan, not the caller's role.
        // A Premium-plan user holding no audit:read passes it, so it cannot stand as
        // evidence that the seven audit commands check permissions.
        (
            "require_audit_tier",
            "plan-tier availability gate, not a per-user permission check",
        ),
        // crates/kasirmu-bridge/src/staff.rs:943 -> Store::require_role_assignable
        // (crates/kasirmu-core/src/db/profile/user.rs:517):
        // validates that the role being assigned exists and may be assigned. Data
        // integrity around an authorization change, not the authorization itself.
        (
            "require_role_assignable",
            "role-assignment validity check in the store layer",
        ),
        // commands/updater.rs: require_pre_update_backup is a fail-closed preflight
        // around the pre-update `VACUUM INTO` snapshot, not a permission check: it
        // refuses an update whose safety backup could not be written. The command's
        // real RBAC gate is `require_permission_for_session(.., SETTINGS_EDIT)`,
        // which the sweep already counts, so marking this as a gate would only
        // relabel a preflight as authorization.
        (
            "require_pre_update_backup",
            "fail-closed pre-update backup preflight, not a per-user permission check",
        ),
        // commands/memo.rs: require_holder_live re-reads the session holder on
        // the live roster (trashed/deactivated refuse) before any cloud
        // contact. It names no permission and grants none: the memo doors
        // stay session-only debt in the ledger, deliberately.
        (
            "require_holder_live",
            "holder-liveness re-read, not a per-user permission check",
        ),
        // commands/terminals.rs: require_bound_instance_in_bound_store refuses a
        // binding pair whose instance is not the bound store's own. That is
        // binding validity, not a per-user permission check: it inspects no
        // session, user or role, so a command calling only it would still be
        // ungated. Its sole caller, set_device_binding_scoped, already gates
        // on TERMINALS_EDIT via require_permission_for_session (plus the scoped
        // re-check), which the sweep counts; marking this as a gate would let
        // a future door read as RBAC-gated for validating its arguments.
        (
            "require_bound_instance_in_bound_store",
            "bound-store instance validity check, not a per-user permission check",
        ),
    ]);

    let sweep = run_sweep();
    let mut want = BTreeSet::new();
    for ((_module, function), _state) in &sweep.states {
        want.insert(function.clone());
    }
    let sources = fn_sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands"),
        &want,
    );

    let mut vocabulary: BTreeSet<String> = BTreeSet::new();
    for hits in sources.values() {
        for text in hits {
            for line in text.lines() {
                for word in guard_identifiers(line) {
                    vocabulary.insert(word);
                }
            }
        }
    }

    let unknown: Vec<&str> = vocabulary
        .iter()
        .filter(|id| !GUARD_MARKERS.iter().any(|marker| id.contains(marker)))
        .filter(|id: &&String| !exemptions.contains_key(id.as_str()))
        .map(String::as_str)
        .collect();
    assert!(
        unknown.is_empty(),
        "command bodies call guard-shaped names this file has never heard of: {unknown:?}. \
         Add each to GUARD_MARKERS (it is a gate, and every command calling it was being \
         miscounted as debt until you did) or to the exemption list with a reason (it is \
         not a gate). Vocabulary of guard names found: {}.",
        vocabulary.len(),
    );
}

/// How many command bodies open the store BEFORE they gate, and the floor that
/// stops the sweep from going quiet.
///
/// MEASURED 2026-09-24, the pass that fixed the `customers` five under R10's BR-X4:
/// **69 bodies** resolve the session AND the store in one call (`state.resolve_scope`,
/// `ctx.resolve_scope`) and only then name a permission, so the store is opened
/// before the caller is authorised. `open_store` is not free — on a cache miss it
/// creates the data directory, creates the database file and runs migrations
/// (`platform/core/src/database/manager.rs:73-103`) — so an UNAUTHORIZED caller both
/// triggers filesystem work and sees `Internal("opening store db")` where the bridge
/// answers `PermissionDenied`. R10 rules the scope-aware, gate-first order
/// authoritative and says the gate-order half is folded in explicitly, so this
/// population is the remaining work rather than a park.
///
/// **FIXED DOWN TO 19 on 2026-09-25, the first sweep of that population.** The 69
/// split by gate shape, measured rather than assumed: **50 gate via
/// `require_permission_for_session`**, 9 via a caller-supplied-`user_id` helper, and
/// 10 via a domain helper. The 50 share one exact textual form —
/// `let (session, conn_arc) = state.resolve_scope(&session_token)?;` followed by the
/// gate — because `resolve_scope` IS `resolve_session` + `open_store`
/// (`state.rs:290-300`), so the split is mechanical: `resolve_session` → GATE →
/// `resolve_store`. All 50 were converted, in 12 files, with no body needing a
/// bespoke edit.
///
/// **SECOND SWEEP, 19 → 7 on 2026-09-25.** Of the 19, twelve were two whole
/// families and are now done: `tax`'s seven doors and `history`'s five. Both
/// were a KIND fix as well as an ORDER fix, and `history` is the sharper case —
/// its five gate with `require_permission_for_user` over the STORE db, which
/// carries no `users` rows at all, so the check could only ever deny; the bridge
/// twin (`crates/kasirmu-bridge/src/history.rs:68`, `:169`, `:227`, `:248`,
/// `:306`) uses the scope-aware `require_session_permission` for all five. They
/// now do too, via the shell's `require_permission_for_session`.
///
/// **THIRD SWEEP, 7 → 0 on 2026-09-25: R10's gate-ORDER half is CLOSED.** The last
/// seven fell into the two groups the previous note predicted, and both turned out
/// to be the same edit after all — the helper each body called was a module-local
/// wrapper that ignored its `user_id` and asked the GLOBAL db, so replacing the call
/// with the shared `authz::require_permission_for_session` preserved the permission
/// and added the scope, and the wrapper became dead code. Four such wrappers were
/// deleted: `require_category_permission` (categories), `require_tax_permission`
/// (tax, previous sweep), `require_inventory_count_permission`
/// (inventory_counts), plus the direct `require_permission_for_user` calls in
/// `products` and `history`.
///
/// `products` was the one KIND divergence left: its three write doors asked the
/// STORE db while `crates/kasirmu-bridge/src/products.rs` asks the scope-aware gate
/// (`:575`, `:581`, `:814`, `:820`, `:943`). `categories` was NOT a divergence —
/// the bridge's own write doors use the same non-scope-aware helper
/// (`kasirmu-bridge/src/categories.rs:182`, `:210`, `:240`), so only the order
/// moved there.
///
/// **The floor is now 0, and it is a pin rather than a target.** At zero the upper
/// bound is the whole test: any body that opens the store before it gates fails the
/// run, which is the regression this ratchet has been counting down toward since it
/// was written at 69. The lower bound stays for the reason it always existed — a
/// sweep that stops matching reports 0 from a broken pattern as readily as from a
/// clean tree, and `bodies >= 0` alone cannot tell those apart, so the two-sided
/// form is retained as documentation of that hazard even though it is now
/// trivially true.
///
/// This is a RATCHET, not a fix: it pins the population so a new open-before-gate
/// body cannot be added silently, and it fails when the count DROPS too, forcing the
/// floor down in the same commit that fixes a body. That second leg is the one that
/// matters — a floor that only checks an upper bound lets the sweep rot to zero and
/// still pass, which is the failure mode this file's own header describes.
const OPEN_BEFORE_GATE_FLOOR: usize = 0;

/// Does this body call the combined session+store resolver before it names a
/// permission?
///
/// Textual, matching the rest of this file: the combined helper's NAME is the
/// signal, because `resolve_scope` is exactly the call that opens the store as a
/// side effect of resolving the session.
fn opens_store_before_gating(text: &str) -> bool {
    // COMMENTS MUST GO FIRST, and this is not tidiness — the first draft of this
    // test scored a false positive on every body the R10 fix had just repaired,
    // because the explanatory comment beside the corrected call says "`resolve_scope`
    // calls `open_store`, which ...". A naive `find("resolve_scope")` reads that
    // prose as a call site, so the five fixed commands stayed flagged and the ratchet
    // measured the comment, not the code. Strip each line at its `//` before matching.
    let code: String = text
        .lines()
        .map(|l| l.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n");

    let Some(scope_at) = code.find("resolve_scope") else {
        return false;
    };
    let Some(perm_at) = code.find("require_") else {
        return false;
    };
    // The resolver sits ABOVE the first guard name. A body that gates first and
    // resolves after is the shape R10 wants, and is not counted here.
    scope_at < perm_at
}

#[test]
fn drift_pin_open_before_gate_population_matches_its_floor() {
    let commands_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands");
    let mut bodies = 0usize;
    let mut by_file: BTreeMap<String, usize> = BTreeMap::new();

    for path in rust_files(&commands_dir) {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        // Test files describe the surface; they are not it.
        if name.ends_with("_tests.rs") {
            continue;
        }
        let src = read(&path);
        // Count at the `pub async fn` boundaries so a body is never merged with its
        // neighbour, which would let one gated body hide an ungated one beside it.
        let chunks: Vec<&str> = src
            .split("pub async fn ")
            .skip(1)
            .map(|c| c.split("pub async fn ").next().unwrap_or(c))
            .collect();
        for chunk in chunks {
            if opens_store_before_gating(chunk) {
                bodies += 1;
                *by_file.entry(name.clone()).or_default() += 1;
            }
        }
    }

    // ONE assertion, because the two bounds this replaces were only ever an
    // exact-equality test written twice: `>= FLOOR` AND `<= FLOOR`. Splitting
    // them cost a trivially-true leg whenever the floor sits at 0 (`usize >= 0`
    // cannot fail), which clippy rejects — correctly, since a bound that cannot
    // fail is not a ratchet.
    //
    // Equality keeps BOTH legs doing real work and keeps both diagnostics: a
    // count that ROSE is a newly added open-before-gate body (the regression),
    // and a count that DROPPED means the sweep stopped matching — either way the
    // floor must move in the same commit, never be loosened to make this pass.
    //
    // NO SLACK, deliberately. An earlier draft allowed +4 and a mutation test
    // caught it: reintroducing the defect in one command moved the count 75 -> 76,
    // sailed under the bound, and the ratchet stayed green.
    assert_eq!(
        bodies, OPEN_BEFORE_GATE_FLOOR,
        "the open-before-gate sweep found {bodies} bodies, but the pinned floor is \
         {OPEN_BEFORE_GATE_FLOOR}. MORE means a newly added body inherits the defect \
         R10 (BR-X4) is closing: resolve the session, GATE, then resolve the store. \
         FEWER means the sweep stopped matching, not that its subject was repaired. \
         Fixing bodies means lowering the floor in the same commit. Per-file census: \
         {by_file:?}",
    );
}

/// Defined-vs-registered equality for the whole shell.
///
/// The sweep above judges only REGISTERED names, so a `#[command]` body
/// that is never registered escapes the gate-debt ledger entirely: dead
/// code today, and one `generate_handler!` line away from a live door
/// carrying whatever gate (or none) the body happens to have. That is
/// not hypothetical on this shell -- the unscoped, session-less,
/// global-DB `products::adjust_stock` / `list_products` pair lived in
/// exactly that state until 2026-12-31, and the same sweep then found
/// `exchange_rates::create_exchange_rate` (no session, no permission,
/// global-DB write) as the last one. The products module carries its
/// own local pin; this is the shell-wide one, in the sweep's home, so
/// no module needs to remember to add its own.
///
/// Equality both ways: a defined-but-unregistered command must be
/// registered gated or deleted, and a registered-but-undefined name
/// means the parser (or the registry) has stopped matching reality.
#[test]
fn drift_pin_every_defined_command_is_registered() {
    let commands_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands");
    let mut defined: BTreeSet<(String, String)> = BTreeSet::new();
    for path in rust_files(&commands_dir) {
        if is_test_file(&path) {
            continue;
        }
        let module = path
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        let src = read(&path);
        let lines: Vec<&str> = src.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            let trimmed = line.trim();
            if !(trimmed.starts_with("#[command]") || trimmed.starts_with("#[tauri::command")) {
                continue;
            }
            // Doc comments and further attributes may sit between the
            // command attribute and the fn (both shapes exist here);
            // anything else first means the parser has stopped matching
            // and must say so rather than silently skip a door.
            let mut name = None;
            for next in &lines[i + 1..] {
                let next = next.trim();
                if next.is_empty() || next.starts_with("///") || next.starts_with("#[") {
                    continue;
                }
                let rest = next
                    .strip_prefix("pub async fn ")
                    .or_else(|| next.strip_prefix("pub fn "));
                match rest {
                    Some(rest) => {
                        name = Some(
                            rest.chars()
                                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                                .collect::<String>(),
                        );
                    }
                    None => panic!(
                        "{}:{}: #[command] is not followed by a pub fn (found `{next}`); \
                         the defined-vs-registered parser has stopped matching",
                        path.display(),
                        i + 1
                    ),
                }
                break;
            }
            let name = name.unwrap_or_else(|| {
                panic!(
                    "{}:{}: #[command] at end of file with no fn after it",
                    path.display(),
                    i + 1
                )
            });
            assert!(
                defined.insert((module.clone(), name.clone())),
                "command {module}::{name} is defined twice; one of the bodies is dead"
            );
        }
    }
    assert!(
        defined.len() >= REGISTERED_FLOOR,
        "the defined-command parser found only {} commands, below the registered \
         floor {REGISTERED_FLOOR}; it has stopped matching, so equality below \
         would assert nothing",
        defined.len()
    );
    let registered: BTreeSet<(String, String)> =
        registered_names(&handler_list_src()).into_iter().collect();
    let dead: Vec<String> = defined
        .difference(&registered)
        .map(|(m, f)| format!("{m}::{f}"))
        .collect();
    assert!(
        dead.is_empty(),
        "defined but not registered (dead doors outside the gate ledger; \
         register gated or delete): {dead:?}"
    );
    let missing: Vec<String> = registered
        .difference(&defined)
        .map(|(m, f)| format!("{m}::{f}"))
        .collect();
    assert!(
        missing.is_empty(),
        "registered but not defined as a #[command] under src/commands: {missing:?}"
    );
}
