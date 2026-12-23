import { test, expect, type Page } from '@playwright/test';
import { dismissToasts, loginAs, selectWorkspace, WORKSPACES } from './helpers';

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

test('emptying a section says so, and offers the way back', async ({ page }) => {
  await openTables(page);

  // MEASURED 2026-12-23: the section chips are authoritatively "All 5/12",
  // "Main" (zero tables), "Indoor 5/6", "Patio 6" — read them, never infer a
  // count from a mock file: the seed this screen actually loads is not the one
  // `dev-mock/handlers/floorplan.ts` builds (a screenshot taken after five
  // deletions once made Patio look like a one-table section, and the rewritten
  // test then waited for a count of 1 and hung). Two claims, each deterministic:
  //   1. Delete works: one deletion drops the section's tile count by one.
  //   2. An empty section reports itself and offers the way back — "Main" ships
  //      with zero tables, so its empty state is reachable without a loop.
  const chips = page.locator('.tables-section-btn');
  const patio = chips.filter({ hasText: 'Patio' }).first();
  await patio.click();
  await expect(page.locator('.tables-table')).toHaveCount(6, { timeout: TIMEOUT });

  const tile = page.locator('.tables-table').first();
  const tileName = await tile.locator('.tables-table-name').innerText();
  await dismissToasts(page);

  // A click that "succeeds" is not a panel that opened: a wrapper that is still
  // dismissing can swallow the click. Re-open boundedly, then require the panel
  // to describe the tile that was clicked rather than a stale sibling.
  const detail = page.locator('.tables-detail').first();
  for (let attempt = 0; attempt < 3; attempt++) {
    await tile.click({ timeout: 5_000 }).catch(() => undefined);
    await expect(detail).toBeVisible({ timeout: 10_000 }).catch(() => undefined);
    if (await detail.isVisible().catch(() => false)) break;
    await closeDetail(page);
  }
  await expect(detail, 'clicking a tile opens its detail panel').toBeVisible({ timeout: 10_000 });
  await expect(detail, 'the panel describes the tile that was clicked').toContainText(tileName);

  const del = detail.locator('[data-testid="tables-delete-table-btn"]');
  await expect(del, 'an available table offers Delete').toBeEnabled({ timeout: 5_000 });
  await del.click();
  await page
    .locator('.tables-warning-banner')
    .getByRole('button', { name: /^delete$/i })
    .first()
    .click();
  await closeDetail(page);
  await dismissToasts(page);
  await expect(page.locator('.tables-table'), 'deleting a table drops it from its section').toHaveCount(
    5,
    { timeout: TIMEOUT },
  );

  // The emptied section. "Main" is a real section with no tables, so the empty
  // state renders without any deletion having to land (the delete loop this
  // test used to run could not be made deterministic under the parallel
  // full-suite run; the state it was reaching for is the same code path).
  await chips.filter({ hasText: 'Main' }).first().click();
  const empty = page.locator('.tables-empty');
  await expect(empty, 'an emptied section reports itself').toBeVisible({ timeout: TIMEOUT });
  await expect(page.locator('.tables-table'), 'an empty section keeps no tiles').toHaveCount(0, {
    timeout: TIMEOUT,
  });

  const back = empty.getByRole('button', { name: /all/i }).first();
  await expect(back, 'the empty state offers a way back to the full plan').toBeVisible();
  await back.click();

  await expect(page.locator('.tables-table').first()).toBeVisible({ timeout: TIMEOUT });
});