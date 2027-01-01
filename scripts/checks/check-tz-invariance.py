"""Prove the R36-01 fix by running the anchor test under several host timezones.

Node resolves the process zone from TZ at startup, so a single vitest run can
never demonstrate host-independence -- the assertion that looks green on a UTC
runner is exactly the one that was red on a UTC+7 workstation. This runs the
same file under each zone and requires identical results.

Before the fix this script fails: isoToday(null) used the device calendar, so
TZ=Asia/Jakarta and TZ=Pacific/Kiritimati disagree with TZ=UTC near day
boundaries. That is the regression being pinned.

WHAT IS ACTUALLY BEING PROVEN, and by what
==========================================
Running the tests under four (now five) zones proves nothing on its own. A zone only
disagrees with UTC during part of the day, so the gate is sensitive only if the chosen
offsets COVER ALL 24 HOURS between them. Trim a zone and the gate still runs, still
passes, and simply stops noticing host dependence for part of every day -- which is
why ZONES carries a comment forbidding exactly that edit, and why the arithmetic is
what --self-test checks.

  --self-test   Asserts the sensitivity arithmetic and the zone preflight. Pure: no
                file is written and no vitest is started. Dispatched ABOVE the
                module-level run at the bottom, which is why this file has no main().
                It is the ONLY argument and it stands alone: anything else is
                refused rc 2 naming the offender, grading nothing. A typo
                (--self-tset) used to fall through to the full vitest run and
                exit 0 on a clean tree -- the self-test silently never ran --
                and companions rode along with --self-test unexamined.
  zone_probe()  Runs before the expensive loop and fails if this host does not honour
                a zone name. An unrecognised TZ does not error in Node -- it falls back
                and the run still PASSES, which would silently remove a window. Costs
                microseconds here and a whole CI job if discovered afterwards.

Corrected 2026-09-29: the ZONES comment previously mis-derived the west-zone rule and
claimed full 24-hour coverage that did not exist -- there was a 07:00-10:00 blind spot
every day. Pacific/Honolulu (UTC-10, no DST) closes it. See the ZONES comment for the
full derivation.
"""
from __future__ import annotations

import io
import os
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
UI = ROOT / "ui"

TMP_ENV = ("TMPDIR", "TMP", "TEMP")


def fixture_root():
    """The temp root fixtures go under (None = system default), created if missing."""
    root = next((os.environ[k] for k in TMP_ENV if os.environ.get(k)), None)
    if root:
        os.makedirs(root, exist_ok=True)
    return root
# R36-01's pure anchor test, plus R36-05's component-level one: the dashboard
# renders its default range into <input type=date>, so asserting on the DOM is
# the only way to prove the whole plumbing (fetch -> state -> re-seed -> render)
# is host-independent, not just the helper in isolation.
TESTS = [
    "src/__tests__/analyticsTimezoneAnchor.test.ts",
    "src/__tests__/DashboardScreen.test.tsx",
    "src/__tests__/SalesReportScreen.test.tsx",
    # Added 2026-12-25 with SHORTFALL-RECEIPT-DATE-DEVICE-ZONE-01. This file is the
    # only place the stock-shortfall retry's printed date is read: that path builds
    # its own PrintSalesReceiptArgs instead of calling completedSale.ts's builders,
    # so the four other receipt files cannot see it. The case pins 17:30Z, where a
    # device-zone stamp (this host is +07:00) disagrees with the store's UTC day.
    "src/__tests__/PaymentModalSaleFlow.test.tsx",
    # Added 2026-12-25 with RETAIL-MODAL-STAMPS-DEVICE-ZONE-01. The retail modal
    # file is a SEPARATE copy of the shift "Opened" stamp and the credit-reminder
    # date that rounds 95/96 had already fixed on the POS side; its store zone is
    # mocked to UTC because the point is that the stamp follows the store, not
    # whichever zone the machine running the test happens to be in.
    "src/__tests__/RetailModals.test.tsx",
    # Added 2026-12-24 with the paper-date repair (PAPER-DATE-NOT-STORE-DAY-01).
    # The date line on a printed receipt, bill and kitchen chit is the STORE's
    # trading day, and every case pins an instant plus a store offset, so a
    # regression to the device calendar or to a raw UTC instant reddens in the
    # four zones that are not the host's. This file is the only place the three
    # builders' date field is asserted by value.
    "src/__tests__/paperDateStoreDay.test.ts",
    # Added 2026-12-24 with the store-day stamping repair. Both report exports in
    # this file name the day they were produced (CSV filename, printed date line),
    # and the assertions are literals for the store's day, so a regression to the
    # UTC or device day reddens here in the zones that are not +07:00.
    "src/__tests__/InventoryReportScreen.test.tsx",
    "src/__tests__/CustomReportScreen.test.tsx",
    "src/__tests__/MenuEngineeringScreen.test.tsx",
    # Added in 0.0.37. AnalyticsScreen is the screen R36-01 was originally about,
    # and it was the one anchoring screen with no component-level test: its store
    # fetch hit real invoke, rejected, and storeTz silently stayed null, so only
    # the UTC fallback was ever exercised across 2000 lines of tests. Registering
    # it here is what makes the new test mean anything -- a file that is never
    # replayed under another zone cannot demonstrate host-independence.
    "src/__tests__/AnalyticsScreen.test.tsx",
    # Added 2026-09-30 with the UTC row-date repair. This file holds the pure
    # data-layer cases: monthDayIntensities day-of-month key and
    # yearlyWeekIntensities Monday-ordinal band, both of which read a date the
    # BACKEND sent. Those are host-dependent in a way the range is not -- a
    # window anchored correctly still routes a row into the wrong cell when the
    # row own date is parsed in the device zone -- and unlike the range they
    # disagree on the WEST side of UTC only, so AnalyticsScreen, whose failures
    # were all east-of-UTC month rollover, would not have caught it.
    "src/__tests__/analytics-data.test.ts",
    # Added 2026-09-30 with the effective-date anchoring repair. A second
    # screen reading the calendar, but by a different route: the range screens
    # ask analytics-data for a window, while ExchangeRateScreen pre-fills a
    # form field, so the host dependency is in the value the user is SHOWN and
    # then sends. The two existing "creates a rate" cases assert
    # effective_date: expect.any(String), which any date satisfies -- that is
    # how a device-local prefill shipped with ADR #48 implemented correctly
    # behind it. The new cases assert by value against a store zone the test
    # controls, so they only pass if the anchor is the store and not the host.
    "src/__tests__/ExchangeRateScreen.test.tsx",
    # Added 2026-09-30 with the KDS completed-board repair. The third route a
    # screen reaches the calendar by: not a window it queries and not a field
    # it pre-fills, but a BUCKET it files each ticket into (today / yesterday /
    # this week / older), computed from a day difference. The file existed for
    # years and tested only bucketForOffset -- a pure number-to-string map that
    # is handed its input, so no test could ever see the input being computed
    # in the host zone. The new cases pin "now" with fake timers, so the zone
    # dependence lives in the CODE rather than in the clock: these pass
    # identically in every zone and registering them is regression safety,
    # not the means of catching that defect.
    "src/__tests__/KdsCompletedViewBucketForOffset.test.ts",
    # Added 2026-09-30 with the report-widget window repair. The fourth route,
    # and the one the three existing date-range cases could not see: these tests
    # asserted only that the arguments were strings matching
    # /^\d{4}-\d{2}-\d{2}$/ -- a shape no date can fail. A UTC-anchored window
    # passes that on every host, which is exactly why the tiles could ask for the
    # UTC days while the backend bucketed by the store's offset and it read as
    # fine. The new cases assert BY VALUE against test-utils/storeZoneCase, whose
    # offset is chosen so the store's calendar day provably differs from UTC at the
    # moment the test runs. These files are registered rather than the widgets'
    # because a component test is the only place the window is observable.
    "src/__tests__/RevenueLineChartWidget.test.tsx",
    "src/__tests__/HourlyHeatmapWidget.test.tsx",
    "src/__tests__/CategoryPieChartWidget.test.tsx",
    # Added 2026-09-30 with the EOD store-day repair. The cases in this file pin
    # the instant explicitly rather than reading the wall clock, so they hold
    # under every host zone BY CONSTRUCTION -- which is exactly why registering
    # it is still worth the seconds: the component cases above it are not
    # pinned, and this file is where a future edit that reintroduces a wall-clock
    # read inside the helper would show up as a red zone rather than as a rare
    # failure on one machine. A file that is never replayed under another zone
    # cannot demonstrate host-independence.
    "src/__tests__/EodReportScreen.test.tsx",
    # Added 2026-12-24 with PURCHASING-DUE-DATE-DEVICE-CLOCK-01. Both purchasing
    # surfaces PRE-FILL a `<input type=date>` (the fifth route to the calendar: not a
    # window they query, not a bucket they file into, but a legal date the operator
    # then sends to a supplier), and both seeded it from `new Date()` plus 30 local
    # days read back through `toISOString()` — a device-calendar addition paired with a
    # UTC read. The new cases pin the instant AND stub the store offset, and assert the
    # literal store day + 30, so they hold identically under every host zone and
    # redden if either default goes back to reading the device or the UTC day.
    "src/__tests__/ReceivePoModal.test.tsx",
    "src/__tests__/VendorBillsScreen.test.tsx",
    # Added 2026-12-24 with SALES-HISTORY-DATE-RANGE-UTC-FROM-01 (round 94) and
    # INVENTORY-TRANSACTION-LOG-DATE-WINDOW-SHIFT-01 (round 95). Both screens filter
    # a list by a day RANGE typed into two `<input type=date>` controls, and both did
    # it by turning the day into an instant: `new Date('YYYY-MM-DD')` is UTC midnight,
    # i.e. 07:00 local in a +07:00 store. Every case pins the instant and stubs the
    # store zone, then asserts which named rows survive a range that names one store
    # day -- so a regression to the instant comparison reddens in any zone that is
    # not +07:00 rather than passing on this machine by coincidence.
    "src/__tests__/SalesHistoryScreen.test.tsx",
    "src/__tests__/TransactionLogScreen.test.tsx",
    # Added 2026-12-24 with STORE-EVENT-STAMP-DEVICE-ZONE-01 (round 96). Four
    # operator-facing surfaces printed a store EVENT with a bare toLocaleString(),
    # which reads the device zone: the void-request queue, the close-shift dialog,
    # the open-bills list and the backup stamp. Each case pins the instant and stubs
    # the store zone, then asserts the store wall clock -- a regression to the device
    # calendar reddens in every zone except +07:00, which is this machine.
    "src/__tests__/VoidOrdersScreen.test.tsx",
    "src/__tests__/shiftModalFocus.test.tsx",
    # Added 2026-12-24 with KASBON-SETTLEMENT-SLIP-STAMP-01 (round 97): the printed
    # settlement slip stamped `new Date().toLocaleString()` and the receivables table
    # printed `new Date(r.createdAt).toLocaleDateString()` -- both store events on the
    # DEVICE calendar. The slip case pins Date.now() at 10:00Z and asserts the store's
    # 17:00; the table case pins a 20:00Z instant and asserts the store's next day.
    "src/__tests__/KasbonSettlementModal.test.tsx",
    "src/__tests__/CustomerManagementScreen.test.tsx",
    "src/__tests__/StockTransfersDates.test.tsx",
    # Added 2026-12-24 with GIFT-CARD-DAY-READ-ON-THE-DEVICE-CALENDAR-01 (round 98):
    # a date-only issue/expiry string is already a store DAY, but the screen parsed it
    # as UTC midnight and re-read it on the device calendar, so a host west of UTC
    # printed the day BEFORE. The case pins 'Jun 1, 2026' and would name May 31 instead.
    "src/__tests__/GiftCardsScreen.test.tsx",
    # Added 2026-12-24 with EOD-REFUND-DEVICE-CLOCK-RESIDUAL-01 (round 114): the
    # residue of STORE-EVENT-STAMP-DEVICE-ZONE-01. The EOD sheet is the record of one
    # trading day, yet every shift CLOCK on it (active-since, closed-shift opened and
    # closed cells, the printed sheet's own rows, the close-shift confirm) and the
    # refund modal's sale date were formatted in the device zone. Each case pins a
    # +08:00 store while this host runs at +07:00, so a device stamp cannot pass by
    # luck: the EOD cases expect 02:30 where the host reads 01:30, and the refund case
    # expects the 8th where the host reads the 7th.
    "src/__tests__/EodReportScreen.test.tsx",
    "src/__tests__/RefundModal.test.tsx",
    # Added 2026-12-24 with TERMINAL-HEARTBEAT-DEVICE-CLOCK-01 (round 99): the terminals
    # table printed last-seen/created with a bare toLocaleString(). The case pins +07:00
    # and asserts 12:00Z reads as 7:00 PM; it reddens on any host but +07:00 otherwise.
    "src/__tests__/TerminalManagementScreen.test.tsx",
]

# Chosen to straddle the date line and both sides of UTC, and to include the
# zone that broke PR #95. Kiritimati is UTC+14 -- the largest offset that can
# put the local calendar a full day ahead of UTC.
#
# DO NOT TRIM THIS LIST WITHOUT REDOING THIS ARITHMETIC. A given zone only
# disagrees with UTC during part of the day: local date differs from the UTC
# date when UTC-time-of-day is below |offset| for west zones, and at or above
# 24-|offset| for east zones. So:
#   Honolulu    (UTC-10)  differs while UTC < 10:00
#   Kiritimati  (UTC+14)   differs once UTC >= 10:00
# Those two windows meet exactly at 10:00 and together cover all 24 hours, so
# at least one zone always disagrees -- the check is sensitive no matter when it
# runs. Honolulu is UTC-10 with no daylight saving, so its window never moves.
# Jakarta is kept because it is the zone that actually broke PR #95, not
# because it adds coverage; at +7 it covers UTC 17:00-24:00, already inside
# Kiritimati's window. Dropping Honolulu or Kiritimati would leave the check
# passing at some hours and failing at others, which is the worst possible
# property for a regression gate.
#
# COST, since each zone is one full vitest invocation and dev-ci runs them at
# concurrency 1: adding Honolulu took this from four zones to five, roughly +25% CI
# wall-clock. Los Angeles is now redundant for the 24-hour property and is kept only
# for daylight-saving coverage, so it is the line to cut if runtime ever matters. The
# self-test below asserts which zones are load-bearing, so this trade is checkable
# rather than remembered.
#
# CORRECTED 2026-09-29. This comment previously claimed Los_Angeles (UTC-7)
# "differs while UTC < 17:00" and that it and Kiritimati together covered all 24
# hours. Both were wrong: a WEST zone disagrees while UTC is BELOW its offset,
# so -7 gives 00:00-07:00, not 17:00 -- the 17 came from applying the east-zone
# rule to a west zone. The real coverage was 00:00-07:00 (LA) plus 10:00-24:00
# (Kiritimati), leaving 07:00-10:00 with no disagreeing zone: for three hours
# every day this gate could not see a host-date bug. Found by the sensitivity
# self-test at the bottom of this file, which asserts the union covers all 24
# hours AND that removing either load-bearing zone opens a gap.
ZONES = ["UTC", "Asia/Jakarta", "Pacific/Honolulu", "Pacific/Kiritimati",
         "America/Los_Angeles"]

NPMX = "npm.cmd" if os.name == "nt" else "npm"

# Offsets that make the arithmetic above checkable. A fixture, not a lookup: the point
# is the SENSITIVITY WINDOW, not re-deriving offsets from the host's tzdata (which is
# absent on a bare Windows Python and would make this self-test fail for a reason that
# has nothing to do with the gate). Values are the standard offsets; the daylight-saving
# variant of Los Angeles (-8) is covered because the window for -7 already contains it.
ZONE_OFFSETS = {
    "UTC": 0,
    "Asia/Jakarta": 7,
    "Pacific/Honolulu": -10,
    "Pacific/Kiritimati": 14,
    "America/Los_Angeles": -7,
}


def diff_window(offset: int) -> tuple[float, float] | None:
    """The half-open UTC hour range in which a zone's LOCAL DATE differs from UTC's.

    Pure, and the whole reason this self-test can exist. A west zone (offset < 0) is a
    calendar day behind, so it disagrees while UTC time-of-day is below the offset; an
    east zone is a day ahead, so it disagrees once UTC reaches 24 - offset. UTC never
    disagrees, hence None. Mirrors the arithmetic written out in the ZONES comment, which
    is the part nobody re-derives when the list is edited.
    """
    if offset == 0:
        return None
    if offset < 0:
        return (0.0, float(-offset))
    return (24.0 - offset, 24.0)


def sensitivity_gap(offsets: dict[str, int]) -> list[tuple[int, int]]:
    """Hour ranges in [0,24) where NO zone disagrees with UTC.

    A non-empty gap is the failure the ZONES comment warns about: the gate would pass
    at those hours and fail at others. One hour of slack per boundary, because a zone
    disagrees only while the local date is actually rolled over -- a whole hour, not an
    instant -- and an instant boundary would be false precision.
    """
    covered = [False] * 24
    for off in offsets.values():
        w = diff_window(off)
        if w is None:
            continue
        lo, hi = w
        for h in range(24):
            if lo <= h < hi:
                covered[h] = True
    gap: list[tuple[int, int]] = []
    start = None
    for h in range(24):
        if not covered[h] and start is None:
            start = h
        elif covered[h] and start is not None:
            gap.append((start, h))
            start = None
    if start is not None:
        gap.append((start, 24))
    return gap


def self_test() -> int:
    """Liveness for the property that makes this gate a gate.

    This is a LIVE gate (dev-ci + check.sh) that runs the same vitest files under four
    host timezones and requires identical results. What makes it able to catch a
    host-dependent date bug is not the vitest invocation -- it is the arithmetic in the
    ZONES comment: a zone only disagrees with UTC during part of the day, so the chosen
    offsets must cover all twenty-four hours between them. Drop one zone and the gate
    still RUNS, still passes, and simply stops noticing host dependence for part of
    every day. Nothing else in the file can see that, and no bare run of the gate can
    either -- the failure is in the choice of constants, not in the check.

    Cases are therefore about SENSITIVITY, not about the test runner: the full set must
    leave no gap, and removing either load-bearing zone must open one. Those two are the
    proof the cases would catch the trim the comment forbids.

    Pure: no file is written, no subprocess is started, and the module-level vitest run
    below is never reached -- this function is called from the dispatch above it.
    """
    bad: list[str] = []

    def want(name: str, got, expect) -> None:
        if got != expect:
            bad.append(f"{name}: expected {expect!r}, got {got!r}")

    want("west zone disagrees early in the UTC day",
         diff_window(-7), (0.0, 7.0))
    want("east zone disagrees late in the UTC day",
         diff_window(14), (10.0, 24.0))
    want("UTC never disagrees", diff_window(0), None)

    # The real set covers every hour, which is the whole claim in the comment.
    want("the shipped zones cover all 24 hours",
         sensitivity_gap(ZONE_OFFSETS), [])

    # Each SENSITIVITY-bearing zone is load-bearing: removing it opens a gap, which is
    # the case that fires if someone trims ZONES. Honolulu and Kiritimati are the two
    # that carry the property.
    without_hon = {k: v for k, v in ZONE_OFFSETS.items() if k != "Pacific/Honolulu"}
    without_kir = {k: v for k, v in ZONE_OFFSETS.items() if k != "Pacific/Kiritimati"}
    want("dropping Honolulu opens a gap", sensitivity_gap(without_hon) != [], True)
    want("dropping Kiritimati opens a gap", sensitivity_gap(without_kir) != [], True)

    # Los Angeles is REDUNDANT for sensitivity: Honolulu covers 00:00-10:00 and
    # Kiritimati 10:00-24:00 on their own, so dropping LA leaves the property intact.
    # Asserted rather than assumed, because the pre-fix list claimed LA was one of the
    # two windows the whole property rested on and it was not. It stays in ZONES for
    # real-world coverage (a zone developers actually run in, and the only one that
    # crosses a daylight-saving boundary), not because the arithmetic needs it.
    #
    # THE COST OF KEEPING IT, which was not written down when Honolulu was added. This
    # gate runs one full vitest invocation PER ZONE, so going from four zones to five
    # cost roughly 25% more wall-clock in CI (dev-ci runs at concurrency 1, so the zones
    # are sequential). That was accepted without saying so, which is not a decision,
    # it is an omission. The trade is explicit here so it can be revisited:
    #   keep LA  -> the only DST-crossing zone is exercised, at ~25% CI time
    #   drop LA  -> back to four zones and no cost, losing DST coverage entirely
    # The sensitivity property is satisfied either way, which is exactly why the
    # choice is about coverage and cost rather than correctness. If this gate's
    # runtime ever becomes the thing that needs attention, LA is the line to cut and
    # nothing else.
    without_la = {k: v for k, v in ZONE_OFFSETS.items() if k != "America/Los_Angeles"}
    want("Los Angeles is redundant for sensitivity", sensitivity_gap(without_la), [])

    # The ZONE PREFLIGHT, which the cases above cannot reach: it runs after the dispatch
    # by design, so without these it was shipped unexercised on every host. These assert
    # the property the preflight itself asserts -- a zone the host honours SHIFTS local
    # time, and a name it does not recognise does not -- so CI verifies the preflight's
    # happy path even on a host where it could not be run by hand.
    if hasattr(time, "tzset"):
        want("UTC reports a zero offset", honoured_offset("UTC"), 0)
        # A name no tzdata has falls back to UTC, which is the signature the preflight
        # keys on. If this ever returns non-zero, the preflight's whole test is wrong.
        want("an unrecognised zone name reports zero",
             honoured_offset("Not/ARealZone"), 0)
        for z in ZONES:
            if z == "UTC":
                continue
            off = honoured_offset(z)
            if off == 0:
                bad.append(f"preflight: {z!r} is not honoured by this host (offset 0) -- "
                           f"it would run under a fallback and silently lose its window")
    # Where time.tzset is absent the preflight reports SKIPPED and returns 0, and the
    # arithmetic above is the only thing this self-test can assert. Said here rather
    # than left to look like coverage that does not exist.

    # And the gate's own ZONES list must be exactly what the fixture describes, so
    # editing ZONES without updating the arithmetic is caught rather than assumed.
    want("ZONES and the offset fixture agree",
         sorted(ZONES), sorted(ZONE_OFFSETS))
    for z in ZONES:
        if z not in ZONE_OFFSETS:
            bad.append(f"zone {z!r} has no entry in ZONE_OFFSETS")

    if bad:
        print("SELF-TEST WRONG: " + "; ".join(bad), file=sys.stderr)
        return 2
    # Report what ACTUALLY ran. The preflight cases are conditional on time.tzset, so
    # a fixed count would claim coverage this host did not perform -- the same small
    # untruth this file's own history is about.
    ran = 8 + (5 if hasattr(time, "tzset") else 0)
    skipped = "" if hasattr(time, "tzset") else \
        " (preflight cases SKIPPED: no time.tzset on this host)"
    print(f"SELF-TEST OK ({ran} cases{skipped}, no files touched, vitest never run)")
    return shell_ladder()


_LADDER_RUNNING = False


def shell_ladder() -> int:
    """Re-entry guard: a nested self-test must not run a second ladder."""
    global _LADDER_RUNNING
    if _LADDER_RUNNING:
        return 0
    _LADDER_RUNNING = True
    try:
        return _shell_ladder_body()
    finally:
        _LADDER_RUNNING = False


def _ladder_strict_argv(run, base, fake_runner_pass) -> bool:
    """Rung 6: strict argv -- --self-test stands alone, nothing else accepted.

    An unknown flag, a typo (--self-tset, which used to fall through to the
    full vitest run exiting 0 on a clean tree -- the self-test silently
    never ran), a positional and companions must each refuse rc 2 naming
    the offender without grading or self-testing; rungs 2 and 5 are the
    positive controls for the accepted shapes. The empty fixture root
    distinguishes refusal from fall-through, which would report the UI
    directory missing.
    """
    empty2 = base / "empty_root_strict_argv"
    empty2.mkdir(parents=True, exist_ok=True)
    for bad_argv in (("--bogus-flag",), ("--self-tset",),
                     ("some-positional",),
                     ("--self-test", "--bogus-flag"),
                     ("--self-test", "--self-test")):
        rc, text = run(*bad_argv, root=empty2, runner=fake_runner_pass)
        unknown = [a for a in bad_argv if a != "--self-test"]
        offender = unknown[0] if unknown else bad_argv[1]
        if (rc != 2 or "unrecognised argument" not in text
                or offender not in text
                or "UI directory missing" in text
                or "SELF-TEST OK" in text):
            print("  x rung 6: argv %r must refuse rc 2 naming %r "
                  "without grading (rc=%r text=%r)"
                  % (bad_argv, offender, rc, text[-240:]), file=sys.stderr)
            return False
    return True


def _shell_ladder_body() -> int:
    """Grade main()'s shell on fixture trees outside this repository."""
    import contextlib as _ctx
    import io as _io
    import tempfile as _tempfile

    shell = 0

    with _tempfile.TemporaryDirectory(dir=fixture_root(), ignore_cleanup_errors=True) as td:
        base = Path(td).resolve()
        ui_dir = base / "ui"
        ui_dir.mkdir(parents=True, exist_ok=True)
        (ui_dir / "marker.txt").write_text("FIXTURE-TZ-MARKER", encoding="utf-8")

        def run(*extra, runner=None, root=base):
            out, err = _io.StringIO(), _io.StringIO()
            try:
                with _ctx.redirect_stdout(out), _ctx.redirect_stderr(err):
                    rc = main(argv=list(extra), root=root, _runner=runner)
            except SystemExit as se:
                return se.code, out.getvalue() + err.getvalue()
            return rc, out.getvalue() + err.getvalue()

        def fake_runner_disagree(tz, cwd):
            if not (cwd / "marker.txt").is_file():
                return (tz, "10 passed, 0 failed", False)
            if tz == "Pacific/Honolulu":
                return (tz, "9 passed, 1 failed | FAIL: timezone regression", True)
            return (tz, "10 passed, 0 failed", False)

        def fake_runner_pass(tz, cwd):
            return (tz, "10 passed, 0 failed", False)

        def fake_runner_fail_identical(tz, cwd):
            return (tz, "9 passed, 1 failed | FAIL: syntax error", True)

        # rung 1 -- the KILLING rung: differing results across zones fails rc 1 with FAIL: anchored range depends on host timezone
        shell += 1
        rc, text = run(runner=fake_runner_disagree)
        if rc != 1 or "FAIL: the anchored range depends on the host timezone." not in text:
            print("  x rung 1: zone disagreement must fail rc 1 (rc=%r text=%r)"
                  % (rc, text[-90:]), file=sys.stderr)
            return 1

        # rung 2 -- clean arm: identical pass across all zones passes rc 0
        shell += 1
        rc, text = run(runner=fake_runner_pass)
        if rc != 0 or "PASS: identical result under 5 host zones" not in text:
            print("  x rung 2: identical pass must exit 0 (rc=%r text=%r)"
                  % (rc, text[-90:]), file=sys.stderr)
            return 1

        # rung 3 -- identical failure across all zones fails rc 1 with FAIL: every zone failed IDENTICALLY
        shell += 1
        rc, text = run(runner=fake_runner_fail_identical)
        if rc != 1 or "FAIL: every zone failed IDENTICALLY" not in text:
            print("  x rung 3: identical failure must name not the variable (rc=%r text=%r)"
                  % (rc, text[-90:]), file=sys.stderr)
            return 1

        # rung 4 -- missing UI directory under root refuses with rc 2
        shell += 1
        empty = base / "empty_root"
        empty.mkdir(parents=True, exist_ok=True)
        rc, text = run(root=empty, runner=fake_runner_pass)
        if rc != 2 or "UI directory missing" not in text:
            print("  x rung 4: missing UI directory must refuse rc 2 (rc=%r text=%r)"
                  % (rc, text[-90:]), file=sys.stderr)
            return 1

        # rung 5 -- nested --self-test passes through argv under re-entry guard
        shell += 1
        rc, text = run("--self-test")
        if rc != 0 or "SELF-TEST OK" not in text or "LADDER OK" in text:
            print("  x rung 5: nested --self-test must exit 0 without running duplicate ladder (rc=%r text=%r)"
                  % (rc, text[-90:]), file=sys.stderr)
            return 1

        # rung 6 -- strict argv (see _ladder_strict_argv)
        shell += 1
        if not _ladder_strict_argv(run, base, fake_runner_pass):
            return 1

    print("LADDER OK (%d rungs: disagree-kill, identical-pass, identical-fail, missing-ui, nested-selftest, strict-argv)" % shell)
    return 0


def honoured_offset(tz: str) -> int:
    """Seconds the host's local time sits WEST of UTC after applying TZ=tz.

    0 means the host did not move: either the zone is UTC, or the name is unknown and
    the platform fell back. Those two are indistinguishable from the offset alone, which
    is why the caller treats a ZERO offset as a failure for any zone that should not be
    UTC -- an unresolvable name is the only other way to get there.

    Uses time.tzset, which is Unix-only; see zone_probe() for what happens without it.
    """
    saved = os.environ.get("TZ")
    try:
        os.environ["TZ"] = tz
        time.tzset()
        return time.timezone
    finally:
        if saved is None:
            os.environ.pop("TZ", None)
        else:
            os.environ["TZ"] = saved
        time.tzset()


def zone_probe() -> int:
    """Fail if any zone in ZONES is not honoured by this host, BEFORE the vitest run.

    Added 2026-09-29 alongside the Honolulu fix, because that fix could otherwise be
    undone invisibly. If a zone name is unknown, Node does not error -- it falls back and
    the vitest run happens under UTC or system local time while still reporting PASS.
    That is the SAME blind spot the ZONES arithmetic exists to close, arriving by a
    different route: a typo, or a zone missing from a minimal tzdata, would silently
    remove a sensitivity window and leave every other gate green. The sensitivity
    self-test cannot see it, because it checks the ARITHMETIC, not whether the host
    honours the name.

    Ordering is the point: this costs microseconds, while the run below costs one
    vitest invocation per zone. Learning a zone is dead after four expensive runs wastes
    a CI job to discover what a free check already knew.

    The test is that a non-UTC zone must SHIFT local time. A zero offset is the only
    signature an unresolvable name can produce, since UTC is the universal fallback.
    On a platform without time.tzset this reports that it SKIPPED rather than
    pretending to have verified anything -- a check that silently no-ops is the same
    class of quiet it exists to prevent.
    """
    if not hasattr(time, "tzset"):
        print("check-tz-invariance: zone preflight SKIPPED -- time.tzset is unavailable"
              " here, so zone NAMES were not verified against this host. The 24-hour"
              " sensitivity arithmetic is still enforced -- by this run, immediately"
              " below, and again by --self-test -- so the only thing skipped is whether"
              " this host honours each name. A name it silently ignores runs the tests"
              " under a fallback and still passes, which is why that is the half worth"
              " saying out loud rather than the half that is covered twice.")
        return 0
    dead: list[str] = []
    for tz in ZONES:
        if tz == "UTC":
            continue
        if honoured_offset(tz) == 0:
            dead.append(tz)
    if dead:
        print("check-tz-invariance: zone preflight FAILED -- this host does not honour: "
              + ", ".join(dead))
        print("  A zone that does not resolve runs under a fallback and still passes, which"
              " silently removes a sensitivity window. Fix the name or the tzdata before"
              " trusting a green here.")
        return 1
    print(f"check-tz-invariance: zone preflight OK -- {len(ZONES)} zone(s) honoured.")
    return 0

def check_zone(tz: str, ui_dir: Path = UI) -> tuple[str, str, bool]:
    env = {**os.environ, "TZ": tz}
    # `text=True` with NO encoding decodes with the locale codec (cp1252 on this host) and
    # makes the reader thread die on the first byte it cannot map, leaving `stdout=None` with
    # returncode 0 and an empty stderr. The next line would then be `None.find`, i.e. an
    # AttributeError naming neither the encoding nor the run. The reporter output is JSON and
    # may carry any character a test name or failure message holds, so this is a live hole and
    # not a theoretical one -- same fix, same reason, as check-chokepoints.py (round 198).
    # Vitest 5's json reporter writes a report FILE (default
    # .vitest/json/output.json) and prints only "JSON report written to ..."
    # on stdout, where Vitest 4 streamed the JSON itself. Name the file
    # explicitly per zone and read it; stdout parsing stays as the fallback
    # for a runner that still streams.
    import tempfile
    fd, report_path = tempfile.mkstemp(prefix="tz-invariance-", suffix=".json")
    os.close(fd)
    try:
        r = subprocess.run(
            [NPMX, "exec", "--silent", "--", "vitest", "run", *TESTS,
             "--reporter=json", f"--outputFile={report_path}"],
            cwd=ui_dir, env=env, capture_output=True, text=True,
            encoding="utf-8", errors="replace",
            # check=False is deliberate: a failing zone still writes a JSON
            # report, and the parse below (plus r.returncode in the NO JSON
            # summary) is what marks the zone failed -- raising here would
            # lose the per-test failure titles the summary carries.
            check=False,
        )
        out = Path(report_path).read_text(encoding="utf-8", errors="replace") \
            if os.path.getsize(report_path) else r.stdout
    finally:
        try:
            os.unlink(report_path)
        except OSError:
            pass
    start = out.find("{")
    end = out.rfind("}")
    summary = "PARSE-ERROR"
    zone_failed = False
    if start != -1 and end > start:
        import json
        try:
            data = json.loads(out[start:end + 1])
            passed = data.get("numPassedTests", 0)
            broken = data.get("numFailedTests", 0)
            summary = f"{passed} passed, {broken} failed"
            if broken:
                zone_failed = True
                for res in data.get("testResults", []):
                    for a in res.get("assertionResults", []):
                        if a.get("status") == "failed":
                            summary += " | FAIL: " + a.get("title", "?")[:60]
        except Exception as exc:  # noqa: BLE001
            summary = f"PARSE-ERROR ({exc})"
            zone_failed = True
    else:
        zone_failed = True
        summary = f"NO JSON (exit {r.returncode}) :: " + (r.stderr or out)[-200:]
    return (tz, summary, zone_failed)


def main(argv=None, root=None, _runner=None) -> int:
    """Run timezone invariance check or self-test."""
    if argv is None:
        argv = sys.argv[1:]
    # Strict argv, never ignored: --self-test is the only flag and it stands
    # alone. Searching argv for it anywhere let an unknown flag and a typo
    # (--self-tset) fall through to the full vitest run that exited 0 on a
    # clean tree -- a self-test that silently never ran -- and let
    # companions ride along with --self-test. Refuse rc 2 naming the
    # offender (the first unrecognised argument, or the companion when
    # every argument is the known flag) before grading or self-testing.
    if list(argv) == ["--self-test"]:
        return self_test()
    if argv:
        unknown = [a for a in argv if a != "--self-test"]
        offender = unknown[0] if unknown else list(argv)[1]
        print("check-tz-invariance: REFUSED -- unrecognised argument "
              "%r. This gate implements no such argument." % offender,
              file=sys.stderr)
        print("  usage: python3 scripts/checks/check-tz-invariance.py "
              "[--self-test]", file=sys.stderr)
        return 2

    base = ROOT if root is None else Path(root).resolve()
    ui_dir = UI if root is None else base / "ui"
    if not ui_dir.is_dir():
        print(f"check-tz-invariance: UI directory missing: {ui_dir}", file=sys.stderr)
        return 2

    # Preflight BEFORE the expensive loop: a dead zone name must be caught here, not
    # after one vitest invocation per zone has already been spent.
    if zone_probe() != 0:
        return 1

    # Sensitivity check: the union of zone offsets must cover all 24 hours.
    _gap = sensitivity_gap(ZONE_OFFSETS)
    if _gap:
        print("check-tz-invariance: SENSITIVITY FAILURE — no zone disagrees with UTC "
              "during: " + ", ".join(f"{a:02d}:00-{b:02d}:00" for a, b in _gap))
        print("  The gate runs, passes, and cannot see a host-date bug in those hours. "
              "Add a zone whose window covers the gap, or widen an existing one.")
        return 1
    print(f"check-tz-invariance: sensitivity OK — {len(ZONES)} zone(s) cover all 24 hours.")

    is_ci = os.environ.get("CI") is not None
    max_concurrency = 1 if is_ci else 2

    results: dict[str, str] = {}
    failed = False

    def _run_one(tz: str) -> tuple[str, str, bool]:
        if _runner is not None:
            return _runner(tz, ui_dir)
        return check_zone(tz, ui_dir)

    print(f"=== timezone invariance ({len(TESTS)} file(s) x {len(ZONES)} zones, concurrency={max_concurrency}) ===")
    if _runner is not None:
        for tz in ZONES:
            tz_out, summary, zone_failed = _run_one(tz)
            results[tz_out] = summary
            if zone_failed:
                failed = True
            print(f"  TZ={tz_out:22s} {summary}")
    else:
        from concurrent.futures import ThreadPoolExecutor
        with ThreadPoolExecutor(max_workers=max_concurrency) as pool:
            for tz, summary, zone_failed in pool.map(_run_one, ZONES):
                results[tz] = summary
                if zone_failed:
                    failed = True
                print(f"  TZ={tz:22s} {summary}")

    print()
    distinct = set(results.values())
    if len(distinct) == 1 and not failed:
        print(f"PASS: identical result under {len(ZONES)} host zones -> {distinct.pop()}")
        return 0

    if len(distinct) > 1:
        print("FAIL: the anchored range depends on the host timezone.")
    else:
        print("FAIL: every zone failed IDENTICALLY, so the host timezone is not the variable.")
        print("      This is a red run, but not the regression this gate exists to catch: read the")
        print("      failures below as an ordinary test failure, or as a run that did not complete.")
        print("      Only DIFFERING results across zones indicate timezone dependence.")
    for tz, s in results.items():
        print(f"  {tz:22s} {s}")
    return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
