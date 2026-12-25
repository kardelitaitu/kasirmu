#!/usr/bin/env bash
# scripts/verify/verify-scoped-coverage.sh — H-1/H-2 regression guard.
#
# Ensures every registered Tauri command in BOTH shells (desktop and tablet) either:
#  1. Has a corresponding _scoped variant, OR
#  2. Is in the allowlist of commands that are intentionally unscoped -- the shared
#     categories, plus a per-shell list for what only that shell registers.
#
# Usage:  bash scripts/verify/verify-scoped-coverage.sh
#         (run from the workspace root)

set -euo pipefail

cd "$(dirname "$0")/../.."

# ── Self-test ─────────────────────────────────────────────────────────────────
#
# The gate classifies every registered command into twin-covered / allowlist-covered /
# VIOLATION, then exits at its PASS branch. Two silent failures matter here and the
# floors below cannot see either:
#   * the allowlist regex matching by SUBSTRING where the rule is a whole name, so a
#     new command whose name merely contains an allowlisted one reads as covered;
#   * a twin of a DIFFERENT command being accepted as cover for this one.
# The floors catch a DEAD SCAN; these catch a misclassification.
#
# The dispatch must run before the live gate reaches its exit 0, and the predicate must
# not reach into the live body, so it is written standalone here.
# The verdict colours are defined here, not beside the live scan below, because run_shell()
# prints with them and the self-test now calls run_shell() directly (set -u made an
# ordering mistake a hard error: "RED: unbound variable", measured 2026-11-06).
RED='\033[0;31m'
GREEN='\033[0;32m'
NC='\033[0m'

# Whole-name membership in a '|'-separated list, WITHOUT a regex.
#
# This was `grep -qE "^(${allowed})$"`, which is GNU-only: the list always ends in a
# trailing '|' when a shell passes no extra allowlist, and BSD grep rejects the empty
# alternative outright -- `^(a|)$` -> "grep: empty (subexpression", rc 2, no match --
# while GNU grep accepts it. Measured 2026-12-08 on the macOS dev host (AGENTS.md §5):
# every allowlisted command fell through to VIOLATION, 77 phantom failures across
# both shells, while CI on ubuntu/GNU grep stayed green. A rc-2 error inside an `if`
# reads as "not covered", so the failure was silent in exactly the direction this
# gate exists to police.
#
# tr + grep -qxF is the exact-line match the twin check one function below already
# uses, so both halves of the rule now share one portable mechanism. The self-test
# grades THIS helper (it calls classify(), which calls it), not a copy of the regex.
name_in_list() {
    local name="$1" list="$2"
    [ -n "$name" ] && [ -n "$list" ] || return 1
    # A `case` match on the '|'-delimited list, NOT `printf | tr | grep -qxF`.
    #
    # MEASURED 2026-12-24 on the ubuntu runner (PR #146, run 51614588409): the pipeline
    # reported `get_inventory_transaction` as NOT allowlisted even though the shared list
    # has it, and the log carried `tr: write error: Broken pipe` on the line before the
    # violation. `grep -q` exits at its first match while `tr` is still writing, so tr
    # dies of EPIPE; with `set -o pipefail` the pipeline then returns 141 and the
    # allowlist test reads FAIL. It is data-dependent -- the entry must be early enough
    # in the list for grep to exit before tr finishes, and BSD grep on the macOS dev host
    # happens to consume all input first, so this gate was green locally and red in CI.
    # Same lesson as the BSD/GNU regex note above, one layer down: the shared mechanism
    # must not depend on which grep is installed.
    case "|$list|" in
        *"|$name|"*) return 0 ;;
    esac
    return 1
}

# Whole-line membership in a newline-separated list, for the same reason name_in_list no
# longer pipes: `printf | grep -qxF` kills the writer at grep's first match. A here-string
# hands grep a temp file instead of a pipe, so an early match cannot EPIPE the producer
# under `set -o pipefail` and read as "no twin".
line_in_list() {
    local name="$1" list="$2"
    [ -n "$name" ] && [ -n "$list" ] || return 1
    grep -qxF "$name" <<< "$list"
}

# registry_holder <lib_rel> <cmd_rel> -- the file that holds the shell's registry.
#
# The list has lived in the shell's lib.rs since the crate was created, but the shell
# split of 2026-12-10 moved `generate_handler![...]` into
# apps/<shell>-tauri/src/app_builder.rs while lib.rs kept only the module doc. This gate
# then derived ZERO registered commands from lib.rs and stopped at the registered floor
# (rc 1) -- a red verdict about a layout the tree no longer has, not about the commands.
# Resolve the holder by CONTENT: the entry point when it opens the list, else the first
# non-test .rs directly beside it in the same src/ that does. The bracket-at-EOL anchor is
# what keeps a prose mention ("the `generate_handler!` line") from being read as a registry.
# Empty output = nothing in the shell holds a list, and the caller's floor decides.
registry_holder() {
    local lib_rel="$1" cmd_rel="$2" app_src f
    app_src=$(dirname "$cmd_rel")
    if grep -qE 'generate_handler!\[[[:space:]]*$' "$lib_rel" 2>/dev/null; then
        printf '%s' "$lib_rel"
        return 0
    fi
    for f in "$app_src"/*.rs; do
        [ -f "$f" ] || continue
        case "$f" in *_tests.rs) continue ;; esac
        if grep -qE 'generate_handler!\[[[:space:]]*$' "$f" 2>/dev/null; then
            printf '%s' "$f"
            return 0
        fi
    done
    return 1
}

# run_shell() is defined ABOVE the self-test block since 2026-11-06: the self-test grades
# the REAL function, and before the move it could only grade a copy of the classifier while
# the live body stayed untested (the sabotage sweep scored the real one SURVIVED).
run_shell() {
    local shell="$1" lib_rel="$2" cmd_rel="$3" extra_allow="$4" floor_twins="$5" floor_reg="$6"
    local allowed scoped_funcs registered_unscoped registered_count twin_count cmd fn_name
    local lib_holder

    # The registry may not be in lib_rel any more (see registry_holder above). Resolve it
    # before the derivation; on failure keep the caller's path so its own floor reports.
    lib_holder=$(registry_holder "$lib_rel" "$cmd_rel") || lib_holder=""
    if [ -n "$lib_holder" ]; then lib_rel="$lib_holder"; fi

    allowed="${ALLOWLIST}|${extra_allow}"

    # Get all _scoped function names
    # || true is NOT cosmetic: under set -euo pipefail a grep matching nothing exits 1 and
    # the ASSIGNMENT fails, so the whole script dies here before printing anything --
    # measured 2026-10-23 as exit 1 with EMPTY stdout and stderr, which reads to a caller
    # as "the gate had nothing to say" rather than "the gate broke".
    scoped_funcs=$(grep -roh "pub async fn [a-z_]*_scoped" "$cmd_rel" --include="*.rs" 2>/dev/null | sed 's/pub async fn //' | sort -u || true)

    # Get all registered unscoped commands (not _scoped themselves)
    registered_unscoped=$(grep -oE 'commands::[a-z_]+::[a-z_]+,' "$lib_rel" | sed 's/,$//' | grep -v '_scoped$' | sort -u || true)

    # A FLOOR, without which this gate cannot tell "every command is covered" from
    # "the derivation found no commands at all". Both print PASS. The second is not
    # hypothetical: the subject comes from grepping lib.rs for `commands::a::b,`, so
    # a rename, a move to a registration macro, or a change of quoting empties it --
    # and an empty subject makes the loop below run zero times, leaving violations
    # at 0. `set -e` does not save it: the derivation ends in `grep -v`, which exits
    # 0 on empty input, so nothing aborts.
    registered_count=$(printf "%s\n" "$registered_unscoped" | grep -c . || true)
    # The SECOND floor: the twin half of the subject. With a dead twin scan every command
    # falls to the allowlist and the gate prints PASS with twin coverage 0; the registered
    # floor reads only the OTHER half and cannot see it.
    twin_count=$(printf "%s\n" "$scoped_funcs" | grep -c . || true)
    if [ "$twin_count" -lt "$floor_twins" ]; then
        echo -e "${RED}FAIL: derived $twin_count _scoped twin(s) from $cmd_rel -- below the floor"
        echo "  of ${floor_twins}. Every command would fall through to the allowlist and this gate"
        echo "  would print PASS with twin coverage 0. The twin scan is broken, not the tree." >&2
        exit 1
    fi

    if [ "$registered_count" -lt "$floor_reg" ]; then
        echo -e "${RED}FAIL: derived only $registered_count registered command(s) from $lib_rel - below"
        echo "  the floor of ${floor_reg}; the derivation is broken, so this gate would pass by"
        echo "  checking nothing." >&2
        exit 1
    fi

    while IFS= read -r cmd; do
        fn_name=$(echo "$cmd" | awk -F:: '{print $NF}')

        # Check if it has a _scoped counterpart
        if line_in_list "${fn_name}_scoped" "$scoped_funcs"; then
            continue
        fi

        # Check if it's in the allowlist
        if name_in_list "$fn_name" "$allowed"; then
            continue
        fi

        echo -e "${RED}VIOLATION${NC}: [$shell] $cmd has no _scoped variant"
        violations=$((violations + 1))
    done <<< "$registered_unscoped"

    echo "  ($shell: $registered_count registered unscoped command(s), $twin_count _scoped twin(s))"
}

self_test() {
    local fails=0 total=0

    classify() {
        local fn_name="$1" scoped="$2" allow="$3"
        if [ -n "$scoped" ] && line_in_list "${fn_name}_scoped" "$scoped"; then
            echo twin; return
        fi
        if name_in_list "$fn_name" "$allow"; then
            echo allow; return
        fi
        echo violation
    }

    c() {
        local label="$1" want="$2" got
        got="$(classify "$3" "$4" "$5")"
        total=$((total + 1))
        if [ "$got" != "$want" ]; then
            printf '  FAIL %s: expected %s, got %s\n' "$label" "$want" "$got" >&2
            fails=$((fails + 1))
        fi
    }

    # covered: an exact twin exists
    c "a twin covers the command" twin list_products "list_products_scoped" ""
    # the direction that must never go silent
    c "no twin and no allowlist is a VIOLATION" violation orphan_cmd "" ""
    # allowlist covers by whole name
    c "an allowlisted name is covered" allow staff_login "" "staff_login|has_users"
    # WHOLE-NAME, not substring: the over-match a loose regex hides
    c "a name containing an allowlisted one is a VIOLATION" violation staff_login_extra "" "staff_login|has_users"
    # another command's twin must not cover this one
    c "another command twin does not cover it" violation list_product "list_products_scoped" ""
    # an empty twin set covers nothing
    c "an empty twin set covers nothing" violation anything "" ""
    # EPIPE, both branches. `grep -q` exits at its first match while the producer is still
    # writing; `tr`/`printf` then dies of SIGPIPE and `set -o pipefail` reports 141, which
    # every caller reads as "not in the list" -- a false VIOLATION. Measured on this host:
    # 20,000 entries with the match FIRST reproduce it; the ubuntu runner reproduced it at
    # the real allowlist's length (PR #146, run 51614588409, `tr: write error: Broken pipe`).
    # Both rungs pass only because neither branch pipes any more.
    long_allow="get_inventory_transaction|$(printf 'x|%.0s' $(seq 1 20000))x"
    c "an early entry in a long allowlist is covered" allow get_inventory_transaction "" "$long_allow"
    long_twins="$(printf 'list_products_scoped\n%.0s' $(seq 1 20000))"
    c "an early twin in a long twin list covers" twin list_products "$long_twins" ""

    # run_shell() -- the derivation, the two floors and the loop. Every case above grades a
    # COPY of the classifier (`classify` is a re-implementation, deliberately kept out of the
    # live body), so the sabotage sweep scored the REAL run_shell() SURVIVED on 2026-11-06:
    # gutting it left all six cases green while the gate would have checked nothing. Grade the
    # real function over a fixture tree -- two files, no repository, no daemon.
    _probe="$(mktemp -d)"
    printf 'commands::probe::nice,\n' > "$_probe/lib.rs"
    mkdir -p "$_probe/cmd"
    printf 'pub async fn nice_scoped(x: i32) {}\n' > "$_probe/cmd/probe.rs"

    # (a) a twin covers it: no VIOLATION, and the count line proves the derivation ran.
    _out="$( ( ALLOWLIST=""; violations=0; run_shell probe "$_probe/lib.rs" "$_probe/cmd" "" 1 1 ) 2>&1 )" || true
    total=$((total + 1))
    case "$_out" in
        *VIOLATION*)
            printf '  FAIL run_shell(): a twin-covered command was reported as a violation\n' >&2
            fails=$((fails + 1)) ;;
        *"1 registered unscoped command(s), 1 _scoped twin(s)"*) ;;
        *)
            printf '  FAIL run_shell(): the count line is missing or wrong: %s\n' "$_out" >&2
            fails=$((fails + 1)) ;;
    esac

    # (b) no twin -> VIOLATION, named. The direction that must never go silent.
    printf 'pub async fn other_scoped() {}\n' > "$_probe/cmd/probe.rs"
    _out="$( ( ALLOWLIST=""; violations=0; run_shell probe "$_probe/lib.rs" "$_probe/cmd" "" 1 1 ) 2>&1 )" || true
    total=$((total + 1))
    case "$_out" in
        *VIOLATION*"commands::probe::nice"*) ;;
        *)
            printf '  FAIL run_shell(): an uncovered command was not reported: %s\n' "$_out" >&2
            fails=$((fails + 1)) ;;
    esac

    # (b2) the registry moved to a sibling file -- the split shape measured 2026-12-10.
    # Without registry_holder this rung stops at the registered floor (rc 1) on a layout
    # the tree really has, which is exactly the false red the live gate produced.
    _split="$(mktemp -d)"
    printf '//! entry point only\n' > "$_split/lib.rs"
    printf 'tauri::generate_handler![\n  commands::probe::nice,\n  commands::probe::other,\n]\n' > "$_split/app_builder.rs"
    mkdir -p "$_split/cmd"
    printf 'pub async fn nice_scoped(x: i32) {}\npub async fn other_scoped() {}\n' > "$_split/cmd/probe.rs"
    _out="$( ( ALLOWLIST=""; violations=0; run_shell probe "$_split/lib.rs" "$_split/cmd" "" 2 2 ) 2>&1 )" || true
    total=$((total + 1))
    case "$_out" in
        *"2 registered unscoped command(s), 2 _scoped twin(s)"*) ;;
        *)
            printf '  FAIL run_shell(): a registry held by a sibling file was not resolved: %s\n' "$_out" >&2
            fails=$((fails + 1)) ;;
    esac
    rm -rf "$_split"

    # (c) a floor breach refuses. Without this, the derivation collapsing to nothing would
    #     print a clean count line and exit 0 -- the "gate checked nothing" failure.
    _rc=0
    _out="$( ( ALLOWLIST=""; violations=0; run_shell probe "$_probe/lib.rs" "$_probe/cmd" "" 5 1 ) 2>&1 )" || _rc=$?
    total=$((total + 1))
    if [ "$_rc" -eq 0 ] || ! printf '%s' "$_out" | grep -q 'below the floor'; then
        printf '  FAIL run_shell(): a twin floor of 5 over one twin did not refuse (rc=%s)\n' "$_rc" >&2
        fails=$((fails + 1))
    fi
    rm -rf "$_probe"

    if [ "$fails" -gt 0 ]; then
        printf 'SELF-TEST FAILED (%d of %d cases)\n' "$fails" "$total" >&2
        return 2
    fi
    printf 'SELF-TEST OK (%d cases, one temp fixture tree, no daemon)\n' "$total"
    return 0
}

if [ "${1:-}" = "--self-test" ]; then
    self_test
    exit $?
fi

self_test || { echo "CLASSIFIER WENT DEAF: not trusting the scan below." >&2; exit 2; }

violations=0

# Allowlist: commands that are intentionally unscoped.
#
# A `_scoped` variant buys two things, and both are the point of the rule:
# it authenticates a `session_token`, AND it resolves the *session's store*
# rather than the ambient `state.db`. Compare `get_daily_revenue` (locks
# `state.db`, no session, no permission check — anyone who can reach IPC reads
# any store) with `get_daily_revenue_scoped` (session + REPORTS_VIEW + the
# resolved store connection).
#
# So an entry here is a claim that one of those two does not apply. Four
# legitimate categories, and new entries should say which they are:
#
#   1. PRE-AUTH / BOOTSTRAP — no session exists yet, so a session_token cannot
#      be required. staff_login, has_users, bootstrap_owner, create_session,
#      verify_pin, activate_license, check_license_status, get_license_status,
#      get_machine_id, get_hardware_fingerprint, renew/pause/resume_subscription,
#      ping, version, get_device_id, get_local_ip, currency_info, test_auth_connection.
#      The three device-link commands — link_device_google,
#      link_device_email_request, link_device_email_consume — are category 1 on the
#      setup wizard's reasoning, alongside complete_setup and get_setup_status
#      already in this list: they run on a fresh device BEFORE any session exists,
#      so there is no session_token to require. What they resolve is the DEVICE's
#      own licence credentials (kasirmu_bridge::license::stored_credentials), which
#      are per-install rather than per-store, so a _scoped variant would have to
#      invent the very session this flow is in the middle of establishing. Added
#      2026-09-20 with the ADR #54 §2.6 emailed-code half; the Google half had been
#      absent from this list since it landed, which is the drift this gate exists to
#      catch.
#      `start_device_pairing` and `poll_device_pairing` are category 1 on the
#      same reasoning (ADR #56 §2.5): they run on a fresh tablet BEFORE any
#      account or session exists to poll pairing tokens.
#      `get_first_run_state` and `provision_device` are category 1 on the same
#      first-run setup reasoning (ADR #56 §2.1/§2.2): they establish the initial
#      terminal provisioning record before any operator session exists.
#      `get_preset_features` is category 1 on that same first-run reasoning: the
#      wizard's store-type preview runs BEFORE any session exists, and the command
#      takes no session_token at all (apps/desktop-tauri/src/commands/setup.rs:44
#      reads only `state` and the `preset` string), so a _scoped variant would have
#      no session to resolve and nothing store-scoped to isolate — the read is the
#      same preset list on every store. Added 2026-09-23 with de29bb600, which wired
#      the preview to the registry and left the command without a _scoped twin.
#      `export_data_without_session` is category 1/emergency (ADR #58 §2.6 /
#      Q-A Option 3): an emergency data export twin for revoked tenants when
#      session creation is refused.
#      The wizard's three web-sign-in commands — `request_email_login_code`,
#      `verify_email_login_code` and `login_with_email_password` — are category 1
#      on the same pre-auth reasoning as the three device-link commands above.
#      All three take NO session_token (verified:
#      `grep -c session_token apps/desktop-tauri/src/commands/desktop_link.rs` → 0);
#      they run on the setup wizard BEFORE any session exists, and each either
#      CREATES the web session (`verify_email_login_code`, `login_with_email_password`)
#      or is the step that precedes creating it (`request_email_login_code`). A
#      `_scoped` variant would have to resolve the very session this flow is
#      establishing. They authenticate against the tenant the DEVICE already holds
#      (`kasirmu_core::desktop_link` → the resolved server origin), which is
#      per-install rather than per-store, so there is no store to resolve. Recorded
#      as legitimate ungated pre-auth doors in docs/records/journal/JOURNAL.md by 7a5292530
#      (the same slice that raised the registration-gate debt ceiling 75 → 78); this
#      entry is the scoped-coverage half of that same ruling, added 2026-09-24.
#      The three restore commands — `list_restore_candidates`, `restore_status`,
#      `restore_prepare` — are category 2 (GENUINELY GLOBAL). Each DOES take a
#      `session_token` and checks its permission inline
#      (`require_permission_for_session`, SETTINGS_READ for the two readers and
#      SETTINGS_EDIT for the writer — apps/desktop-tauri/src/commands/data.rs), so
#      the AUTHENTICATE half of the rule is satisfied in substance. What they
#      cannot satisfy is the second half: the restore chain operates on the WHOLE
#      DATABASE FILE, not on a store's rows. They pass `state.db_path` to
#      `kasirmu_bridge::data::{list_restore_candidates,restore_status,restore_prepare}`,
#      which work against `ctx.lock_global()` / the `db_path` file — the same
#      reasoning as `export_data`, `import_data`, `create_backup` and
#      `get_backup_status`, already in this list above. A `_scoped` variant would
#      resolve a store connection that the operation never uses. Registered by
#      91500dc0f (C8 S5a, which made the restore chain reachable); added here
#      2026-09-24. NOTE these are NOT a naming-only exception: if the restore chain
#      is ever narrowed to a single store's rows, these three stop being category 2
#      and owe `_scoped` twins.
#
#   2. GENUINELY GLOBAL — the data is not per-store, so store scoping is
#      meaningless; the command still authenticates and checks its own
#      permission inline. This is the whole topology group: topology is a
#      global admin tool keyed by *branch*, and commands/topology/commands.rs
#      locks `state.db` and never resolves a store. load_topology,
#      can_save_topology, apply_topology_diff,
#      recover_pending_topology_apply_at_startup, the four
#      *_topology_template commands — the latter added in d8209477 and missed
#      here until now, which is precisely the drift this gate exists to catch —
#      and the three ADR #46 revision commands, list_topology_revisions,
#      load_topology_revision and pin_topology_revision. All three authenticate
#      a session_token AND check their permission inline (the readers
#      `audit:view`, the writer `topology:write` — pinning decides which deploys
#      stay restorable, which is the authority Apply itself needs), and all
#      three act on topology_revisions in the GLOBAL database keyed by branch
#      (ADR #46 §1), so there is no store to resolve and a _scoped variant would
#      be an empty ceremony.
#      Also: settings_changed_sink, pick_logo_file, list_all_features,
#      set_feature(s)_bulk, get/rotate_key_rotation_info, export/import_data,
#      create_backup, get_backup_status.
#      `get_over_quota_report` is category 2 on the same reasoning as
#      `get_subscription_capabilities` directly above it in the list: it
#      authenticates a `session_token` and checks `settings:read` inline via
#      `require_permission_for_session`, then assesses the TENANT-level quota
#      dimensions — locations, POS registers, warehouses, staff and products —
#      through `Store::assess_downgrade` against `state.db`. A quota is a
#      per-tenant ceiling rather than a per-store one, so those counts are
#      organization-global, no store connection is resolved, and a `_scoped`
#      variant would be an empty ceremony.
#      `get_deployment_info` is category 2 on the same reasoning as
#      `get_over_quota_report` directly above: it authenticates a `session_token`
#      and checks `settings:read` inline via `require_permission_for_session`,
#      then returns the running build version (`env!("CARGO_PKG_VERSION")`). The
#      version is organization-global (identical across every store), so there is
#      no store to resolve and a `_scoped` variant would be an empty ceremony.
#      Added for saas-3 L162 operator tooling (the Diagnostics "About" surface).
#      `get_storage_health` and `record_crash_report` are category 2 on the same
#      "no store to resolve" reasoning, and they are category 1 in the stronger
#      sense of taking no session_token at all: get_storage_health reads the free
#      space of the DISK holding state.db (apps/desktop-tauri/src/commands/health.rs:128,
#      via platform_instance_guard::get_disk_space), and record_crash_report writes
#      the crash telemetry file into the app's own log directory (:173, via
#      AppHandle::path().app_log_dir()). Both are properties of the INSTALLED DEVICE,
#      identical for every store that device serves, so a _scoped variant would have
#      to invent a store it would not then use. Added 2026-10-08, together with
#      export_diagnostics above, which does take a session_token and is category 2.
#      NOTE: export_diagnostics is NOT in the two lines below as a session-less
#      command — it authenticates; it is allowlisted because the archive it writes
#      is device-level telemetry, so the store it resolves does not change its output.
#
#   3. HARDWARE / TERMINAL PATHS — device-driven, scoped by terminal rather
#      than store session: gateway_status, edc_terminal_status, edc_sale,
#      edc_refund, edc_void.
#      `edc_inquiry` and `edc_settle` are category 3 on exactly that reasoning,
#      and they are the same EDC lane as the five above them: both DO take a
#      session_token (apps/desktop-tauri/src/commands/edc.rs:137 and :123 pass it
#      to kasirmu_bridge::edc), so they are already session-authenticated — what
#      they lack is the _scoped SUFFIX, not the security property the suffix
#      exists to buy. The terminal, not the store, is what scopes an EDC batch
#      settlement or a transaction inquiry. Added 2026-10-08; the pair landed
#      without an entry, which is the drift this gate exists to catch.
#
#   4. AUTH-FLOW — these establish or replace a session rather than read store
#      data, so a _scoped variant would be ceremony (scoping resolves a store
#      from a session that these commands are creating or swapping).
#      switch_organization takes session_token + org_id + pin and re-auths — it
#      IS its own scoped operation, so wrapping it in a _scoped variant that
#      resolves the very session it is replacing would be empty ceremony.
#      list_organizations enumerates device-local legal_entities BEFORE any
#      session exists (pre-auth by design, mirroring staff_login / has_users in
#      category 1). Both authenticate inline; neither reads or writes
#      store-scoped data a _scoped variant would isolate. Added for saas-3 L194
#      multi-organization switching.

# The inventory/report entries are the long tail of the same reasoning.
#
# NOTE: adding a name here silences the gate for that command forever, and the
# list is a single regex alternation — a regex line cannot carry a per-entry
# justification, so every NEW entry must add one or two prose lines to the
# matching category block above saying which category it is and why (convention
# started with get_subscription_capabilities and get_over_quota_report, the
# latter added 2026-09-08). Prefer a `_scoped` variant whenever the command
# reads or writes store data.
ALLOWLIST="staff_login|staff_check_username|has_users|bootstrap_owner|create_session|destroy_session|session_keepalive|verify_pin|refresh_picker_ticket|activate_license|check_license_status|get_license_status|get_machine_id|get_hardware_fingerprint|renew_license|pause_subscription|resume_subscription|test_auth_connection|ping|version|get_device_id|get_local_ip|resolve_boot_store|get_subscription_capabilities|get_over_quota_report|get_deployment_info|get_storage_health|record_crash_report|export_diagnostics|complete_setup|dismiss_setup_wizard|get_setup_status|get_enabled_features|load_topology|can_save_topology|apply_topology_diff|recover_pending_topology_apply_at_startup|save_topology_template|load_topology_template|list_topology_templates|delete_topology_template|list_topology_revisions|load_topology_revision|pin_topology_revision|export_data|import_preview|import_data|create_backup|get_backup_status|gateway_status|edc_terminal_status|edc_sale|edc_refund|edc_void|edc_inquiry|edc_settle|send_test_report|save_report_schedule|get_report_schedule|list_all_features|set_feature|set_features_bulk|get_key_rotation_info|rotate_encryption_key|currency_info|pick_logo_file|settings_changed_sink|create_inventory_location|create_inventory_transaction|deactivate_inventory_location|delete_stock_threshold|end_inventory_shift|finalize_sale|get_active_inventory_shift|get_inventory_transaction|get_stock_thresholds|get_workspace_inventory_locations|list_inventory_locations|list_inventory_shifts|list_inventory_transactions|list_inventory_transactions_for_shift|set_stock_threshold|set_workspace_inventory_locations|start_inventory_shift|update_inventory_location|void_pending_sale|list_warehouse_products_at_location|list_organizations|switch_organization|link_device_google|link_device_email_request|link_device_email_consume|export_data_without_session|start_device_pairing|poll_device_pairing|get_first_run_state|provision_device|get_preset_features|request_email_login_code|verify_email_login_code|login_with_email_password|list_restore_candidates|restore_prepare|restore_status"

# ── Tablet-only allowlist (added 2026-11-06) ──────────────────────────────────
#
# The shared list above is the desktop's; the tablet is graded against ALLOWLIST UNION
# this one, because a pre-auth command is pre-auth on both shells. These nine are the
# tablet commands the shared list does not name -- measured 2026-11-06 by running this
# gate's own rule over apps/mobile-tauri, which had never been graded at all.
#
# DEVICE/HOST-LEVEL, NO STORE TO RESOLVE -- same reasoning as create_backup,
# export_diagnostics and send_test_report above:
#   check_app_update, prepare_and_launch_update, start_apk_download
#     the in-app updater. check_app_update resolves a session and requires
#     SETTINGS_READ before it does anything, so it is already authenticated; the other
#     two act on the installed APK, not on store data.
#   create_backup_to
#     writes a backup to a path the operator picks. The store is the session's and is
#     resolved inside kasirmu_bridge::data, exactly as create_backup above does it.
#   get_build_fingerprint, notify_memory_pressure
#     APK signing fingerprint and a memory-pressure hint. Neither opens a database.
#
# PICKER FLOW, GLOBAL DB -- same reasoning as refresh_picker_ticket above:
#   list_workspaces, list_workspace_screens
#     both authenticate with a picker TICKET and read the global db while the operator
#     is still choosing a workspace, before any store can be resolved.
#
# KNOWN DEBT, NOT A BLESSING:
#   open_product_images
#     reads the ambient db with NO session -- the exact hazard this gate exists to
#     catch. It is registered as debt in
#     apps/mobile-tauri/src/commands/registration_gate_debt.generated.rs
#     ("no_session_resolution"), and it is listed here only so the shell can be graded
#     at all. This entry is not an argument that the command is safe; closing it is
#     tracked in that ledger, not here.
TABLET_ALLOWLIST="check_app_update|prepare_and_launch_update|start_apk_download|create_backup_to|get_build_fingerprint|notify_memory_pressure|list_workspaces|list_workspace_screens|open_product_images"

# ── The scan, parameterised by shell ─────────────────────────────────────────
#
# Until 2026-11-06 this gate graded the DESKTOP shell only: its subject came from desktop
# lib.rs and its twins from apps/desktop-tauri/src/commands. The tablet registers 93
# unscoped commands and holds 346 _scoped twins, and none of it was graded -- half the IPC
# surface sat outside the rule written to protect it. Measured with this gate's own rule,
# the tablet has nine commands with no twin and the desktop has zero, so the extension
# costs a per-shell allowlist rather than a repair.
#
# A shell is graded against the SHARED categories plus its own list, so an entry justified
# for one shell cannot silence the other; the desktop keeps exactly the list it had.

echo "=== Scoped Coverage Check ==="
echo "  (each shell against the shared categories plus its own list)"
echo ""

run_shell desktop apps/desktop-tauri/src/lib.rs apps/desktop-tauri/src/commands "" 1 50
run_shell tablet apps/mobile-tauri/src/lib.rs apps/mobile-tauri/src/commands "$TABLET_ALLOWLIST" 100 40

echo ""

if [ "$violations" -gt 0 ]; then
    echo -e "${RED}FAIL: $violations command(s) without _scoped variant or allowlist entry${NC}"
    exit 1
else
    echo -e "${GREEN}PASS: all registered commands covered${NC}"
    exit 0
fi
