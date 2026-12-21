import { test, expect, type Page } from '@playwright/test';
import { loginAs, selectWorkspace, WORKSPACES } from './helpers';

// WHY THIS FILE EXISTS
//
// `tables-empty-filtered` is the tables screen's ONLY empty state. Round 244's filter fix made it
// reachable without meaning to: the branch needs `showEmpty` under a selected section, and
// `showEmpty` had been keyed on the unfiltered list, so it could never be true while any table
// existed. Round 245 mapped the route and stopped one step short. This finishes it.
//
// WHY THE ROUTE IS LONG. `mockSections` is derived ONCE at module load
// (`ui/src/dev-mock/handlers/floorplan.ts:92`) and never recomputed, so a section's chip survives after
// its last table is deleted - the state an operator reaches when they pack a room away.
//
// Every step below was MEASURED in round 245, not assumed:
//
//   the delete guard   activeBill OR occupied disables Delete (`:1422`), so reserved and cleaning
//                      tables ARE deletable and only occupied-or-billed are not;
//   deletable counts   All -> 7, Indoor -> 1, Patio -> 6. INDOOR HAS FIVE OCCUPIED of six, so it
//                      cannot be emptied from the UI at all. Patio is the only choice.
//   the confirmation   an INLINE .tables-warning-banner (`:1278-1298`), not a modal;
//   closing the panel  its own Close button (`:1431`). Escape left it open, which is what broke
//                      round 245's loop: it re-selected the same tile every pass.

const TIMEOUT = 20_000;

/**
 * Acknowledge the workspace memo toasts.
 *
 * WHY: on the tablet project (1024x1366) the floor plan is tall enough that its
 * lower tiles sit behind the two memo banners, which are fixed to the bottom of
 * the viewport. A click aimed at one of those tiles is intercepted by the toast
 * and Playwright retries it until the 90s test timeout -- observed exactly here,
 * where desktop (1366x768, short floor plan) passed in 21s and tablet burned
 * 1.5m and failed. Dismissing the memos is what an operator does before working
 * the floor, and it removes the obstruction instead of tolerating it.
 */
async function acknowledgeMemos(page: Page): Promise<void> {
  const ack = page.getByRole('button', { name: /acknowledge this memo/i });
  for (let i = 0; i < 5 && (await ack.count()) > 0; i++) {
    await ack.first().click({ timeout: 5_000 }).catch(() => undefined);
  }
  await expect(ack, 'memo banners must not cover the floor plan').toHaveCount(0, {
    timeout: 10_000,
  });
}

async function openTables(page: Page): Promise<void> {
  await loginAs(page, 'owner', '1234');
  await selectWorkspace(page, WORKSPACES.RESTAURANT_POS);
  await expect(page.locator('.restaurant-card').first()).toBeVisible({ timeout: TIMEOUT });
  await page.keyboard.press('Shift+L');
  await expect(page.locator('.tables-table').first()).toBeVisible({ timeout: TIMEOUT });
  await acknowledgeMemos(page);
}

/** The detail panel's own Close control - Escape does not dismiss it. */
async function closeDetail(page: Page): Promise<void> {
  const panel = page.locator('.tables-detail');
  // ⚠️ THE PANEL MAY ALREADY BE CLOSING. Measured: after a delete the framework dismisses it on
  // its own, so a click lands on a node that is "detached from the DOM" and times out. Waiting for
  // the panel to be GONE is the real goal - whether this call closed it or the app did.
  if (await panel.count() === 0) return;
  const close = panel.getByRole('button', { name: /^close$/i }).first();
  await close.scrollIntoViewIfNeeded().catch(() => undefined);
  await close.click({ timeout: 3_000 }).catch(() => undefined);
  await expect(panel).toHaveCount(0, { timeout: TIMEOUT });
}

/**
 * Delete the section's deletable tables, closing the panel after each one.
 *
 * Bounded by the count round 245 measured (6 for Patio) rather than an arbitrary guard, so a
 * regression that stops deletion shows up as a failed assertion instead of a silent pass.
 */
async function deleteDeletable(page: Page, expected: number): Promise<number> {
  let deleted = 0;
  for (let pass = 0; pass < expected + 4; pass++) {
    const tiles = page.locator('.tables-table');
    const count = await tiles.count();
    if (count === 0) break;

    let found = false;
    for (let i = 0; i < count; i++) {
      const tile = tiles.nth(i);
      // A tile mid-dismissal is disabled and then detached -- clicking one can
      // never become actionable and retries until the 90s test timeout. Measured
      // 2026-12-08 on the desktop profile: the section was already empty (the
      // snapshot read "No tables in this section") and the loop stalled on a
      // leaving tile labelled "Table 12, Available" with aria-disabled=true.
      // Same hazard closeDetail() documents for the panel, one level down: wait
      // for the node to be gone instead of clicking through it. Skipping it is
      // safe -- a permanently disabled tile could not have an enabled Delete
      // either, and the next pass re-reads the count.
      if (!(await tile.isEnabled().catch(() => false))) continue;
      // A sibling delete can remove the tile between the count() read and the
      // click, leaving `nth(i)` waiting on a locator that no longer exists until
      // the 90s test timeout (observed: `waiting for locator('.tables-table').nth(1)`).
      // BOUND this click the same way the Delete click below is bounded: if the
      // tile detached, the next pass re-reads the count.
      const opened = await tile.click({ timeout: 3_000 }).then(() => true).catch(() => false);
      if (!opened) continue;
      const probe = page.locator('[data-testid="tables-delete-table-btn"]');
      if (await probe.isEnabled()) { found = true; break; }
      await closeDetail(page);
    }
    if (!found) break;

    // The Delete button can detach mid-click while a sibling tile finishes its
    // exit animation and the panel re-renders (measured 2026-12-08 on the desktop
    // profile: "element is not stable" -> "element was detached from the DOM" ->
    // 90s test timeout, with the section already empty). BOUND the click rather
    // than burning the test timeout: if it detaches, the panel is closed by
    // closeDetail and the pass re-reads the tiles -- whether that delete landed
    // is decided by the count, not by this click's promise.
    const del = page.locator('[data-testid="tables-delete-table-btn"]');
    const landed = await del.click({ timeout: 10_000 }).then(() => true).catch(() => false);
    if (!landed) {
      await closeDetail(page);
      continue;
    }
    await page
      .locator('.tables-warning-banner')
      .getByRole('button', { name: /^delete$/i })
      .first()
      .click();
    await closeDetail(page);
    deleted++;
  }
  return deleted;
}

test('emptying a section says so, and offers the way back', async ({ page }) => {
  await openTables(page);

  const chips = page.locator('.tables-section-btn');
  await chips.last().click();

  const emptied = await deleteDeletable(page, 6);
  expect(emptied, 'the section must actually empty').toBeGreaterThan(0);

  const empty = page.locator('.tables-empty');
  await expect(empty, 'an emptied section reports itself').toBeVisible({ timeout: TIMEOUT });
  await expect(page.locator('.tables-table'), 'and shows no tiles').toHaveCount(0);

  const back = empty.getByRole('button', { name: /all/i }).first();
  await expect(back, 'the empty state offers a way back to the full plan').toBeVisible();
  await back.click();

  await expect(page.locator('.tables-table').first()).toBeVisible({ timeout: TIMEOUT });
});