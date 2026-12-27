/**
 * Recurring tasks on the production stack, nothing mocked (L11-US01): a
 * weekly on-call duty on Monday and Thursday is created from a project's
 * page; the dialog previews its rule and next occurrences, one occurrence
 * is removed, and the series shows on the project's page. The worker then
 * creates its occurrences as tickets (L11-US02), listed on the series'
 * page, each linking back to its series. With a resource and a duration,
 * the dialog checks the capacity over the series' horizon (L11-US03).
 *
 * At a fixed time (L11-US06): a Monday slot overlapping a daily review of
 * the same resource is named in the preview, moved to a free time and
 * saved; its occurrence tickets are created, its load counts in the
 * heatmap beyond the 90-day window, and a change from one ticket applies
 * to it and the following ones.
 *
 * Runs with `just compose-e2e` only: deploy/tests/e2e.sh creates the admin
 * and passes E2E_ADMIN_EMAIL and E2E_ADMIN_SECRET.
 */
import { type Page, expect, test } from '@playwright/test';

import { accessibilityViolations } from './fixtures';

const adminEmail = process.env['E2E_ADMIN_EMAIL'];
const adminSecret = process.env['E2E_ADMIN_SECRET'];

test.skip(!adminEmail || !adminSecret, 'needs the compose stack (just compose-e2e)');

async function signIn(page: Page, email: string, secret: string) {
  await page.context().addInitScript(() => localStorage.setItem('mlbpp.language', 'en'));
  await page.goto('/sign-in');
  await page.getByLabel('Email').fill(email);
  await page.getByLabel('Password').fill(secret);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Home');
}

/** Through the API, as the admin signed in on `page`: the project `key`; its id. */
async function project(page: Page, key: string): Promise<string> {
  return page.evaluate(async (key) => {
    const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
    const response = await fetch('/api/v1/nodes', {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'accept-language': 'en', 'x-csrf-token': session.csrfToken },
      body: JSON.stringify({ type: 'project', name: `Operations ${key}`, key }),
    });
    if (response.status >= 300) throw new Error(`project: ${response.status} ${await response.text()}`);
    return ((await response.json()) as { id: string }).id;
  }, key);
}

/** Through the API, as the admin signed in on `page`: a generic resource named `name`; its id. */
async function resource(page: Page, name: string): Promise<string> {
  return page.evaluate(async (name) => {
    const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
    const response = await fetch('/api/v1/resources', {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'accept-language': 'en', 'x-csrf-token': session.csrfToken },
      body: JSON.stringify({ kind: 'generic', displayName: name }),
    });
    if (response.status >= 300) throw new Error(`resource: ${response.status} ${await response.text()}`);
    return ((await response.json()) as { id: string }).id;
  }, name);
}

/**
 * Through the API, as the admin signed in on `page`: in the project `key`
 * (id `projectId`), a daily series `summary` of `resourceId` at the fixed
 * time `start`–`end`, from today.
 */
async function dailySlot(page: Page, key: string, projectId: string, resourceId: string, summary: string, start: string, end: string) {
  const series = await page.evaluate(
    async ({ key, projectId, resourceId, summary, start, end }) => {
      const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
      const form = (await (await fetch(`/api/v1/projects/${key}/issue-form`)).json()) as { types: { id: string; key: string }[] };
      const task = form.types.find((type) => type.key === 'task');
      const response = await fetch(`/api/v1/nodes/${projectId}/recurring-series`, {
        method: 'POST',
        headers: { 'content-type': 'application/json', 'accept-language': 'en', 'x-csrf-token': session.csrfToken },
        body: JSON.stringify({
          summary,
          typeId: task?.id,
          frequency: 'daily',
          startsOn: new Date().toISOString().slice(0, 10),
          resourceIds: [resourceId],
          fixedTime: [{ start, end }],
        }),
      });
      if (response.status >= 300) throw new Error(`series: ${response.status} ${await response.text()}`);
      return ((await response.json()) as { id: string }).id;
    },
    { key, projectId, resourceId, summary, start, end },
  );
  // Its tickets come from the worker: until then its slots bear no ticket key.
  await expect
    .poll(
      () =>
        page.evaluate(async (id) => {
          const response = await fetch(`/api/v1/recurring-series/${id}/occurrences`);
          return response.ok ? ((await response.json()) as { items: unknown[] }).items.length : 0;
        }, series),
      { timeout: 30_000 },
    )
    .toBeGreaterThanOrEqual(7);
}

/** The first Monday at least `days` days from today, `YYYY-MM-DD`. */
function mondayAfter(days: number): string {
  const date = new Date();
  date.setUTCDate(date.getUTCDate() + days);
  while (date.getUTCDay() !== 1) date.setUTCDate(date.getUTCDate() + 1);
  return date.toISOString().slice(0, 10);
}

/** Waits for the dialogs to finish opening: axe reads colors mid-fade otherwise. */
async function animationsDone(page: Page) {
  await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== 'running'));
}

test('a weekly recurring task is previewed and created from a project page', async ({ page }) => {
  test.setTimeout(90_000);
  const run = Date.now().toString(36).toUpperCase().slice(-5);
  const key = `RC${run}`;
  await signIn(page, adminEmail!, adminSecret!);
  await page.goto('/');
  const id = await project(page, key);
  const operator = `On-call operator ${run}`;
  await resource(page, operator);

  await page.goto(`/nodes/${id}`);
  const card = page.locator('app-series-card');
  await expect(card.getByText('No recurring task in this project.')).toBeVisible();
  await card.getByRole('button', { name: 'New recurring task' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { name: 'New recurring task' })).toBeVisible();
  await animationsDone(page);
  await dialog.getByLabel('Title').fill('Weekly on-call duty');
  await dialog.getByLabel('Duration of an occurrence').fill('3h');

  // Monday and Thursday only (the start's day is chosen at first).
  const days = dialog.getByRole('group', { name: 'Days' });
  for (const day of ['Monday', 'Thursday']) {
    const button = days.getByRole('button', { name: day, exact: true });
    if ((await button.getAttribute('aria-pressed')) !== 'true') await button.click();
  }
  for (const day of ['Tuesday', 'Wednesday', 'Friday', 'Saturday', 'Sunday']) {
    const button = days.getByRole('button', { name: day, exact: true });
    if ((await button.getAttribute('aria-pressed')) === 'true') await button.click();
  }
  await expect(dialog.locator('.rule code')).toHaveText('FREQ=WEEKLY;BYDAY=MO,TH');
  const occurrences = dialog.locator('li.occurrence');
  await expect(occurrences).toHaveCount(6);

  // A resource: its capacity is checked over the 12 months of the series.
  await dialog.getByPlaceholder('Add…').fill(operator);
  await page.getByRole('option', { name: operator }).click();
  await expect(dialog.locator('.capacity-line')).toHaveText(/Capacity checked over 12 months: no conflict\./);
  expect(await accessibilityViolations(page)).toEqual([]);

  // The first occurrence removed: restorable, the next ones shown.
  const first = (await occurrences.first().locator('.date').textContent())?.trim() ?? '';
  await occurrences.first().getByRole('button', { name: /^Remove the occurrence of/ }).click();
  await expect(dialog.locator('.removed mat-chip')).toHaveCount(1);
  await expect(occurrences.first().locator('.date')).not.toHaveText(first);

  await dialog.getByRole('button', { name: 'Create the series' }).click();
  await expect(dialog).toBeHidden();
  const series = card.locator('li.series');
  await expect(series).toHaveCount(1);
  await expect(series.locator('.name')).toHaveText('Weekly on-call duty');
  await expect(series.locator('.rule')).toContainText('Every week on');
  await expect(series.locator('.rule')).toContainText('Monday');
  await expect(series.locator('.rule')).toContainText('Thursday');
  await expect(series.locator('.meta')).toContainText('3 h');

  // The worker creates its occurrences ahead as tickets (L11-US02): the
  // series' page lists them, each links back to the series.
  await series.getByRole('link', { name: 'Weekly on-call duty' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toContainText('Weekly on-call duty');
  // A missed occurrence stays open, marked late, by default (L11-US05).
  await expect(page.locator('.details')).toContainText('Keep it open, marked late, and alert its assignee');
  const upcoming = page.locator('section.occurrences').first().locator('tbody tr');
  await expect(async () => {
    await page.reload();
    await expect(upcoming.first()).toBeVisible({ timeout: 2_000 });
  }).toPass({ timeout: 30_000 });
  expect(await upcoming.count()).toBeGreaterThan(10);
  expect(await accessibilityViolations(page)).toEqual([]);
  await upcoming.first().getByRole('link').click();
  const badge = page.locator('a.series-badge');
  await expect(badge).toContainText('Occurrence of “Weekly on-call duty”');
  await badge.click();
  await expect(page.getByRole('heading', { level: 1 })).toContainText('Weekly on-call duty');

  // L11-US04: changed for all its occurrences from its page, then deleted.
  await page.getByRole('button', { name: 'Change', exact: true }).click();
  const change = page.getByRole('dialog', { name: 'Change the recurring task' });
  await animationsDone(page);
  await change.getByLabel('Title').fill('Weekly on-call duty (team)');
  await change.getByRole('button', { name: 'Save the changes…' }).click();
  const scope = page.getByRole('dialog', { name: 'Which occurrences does the change apply to?' });
  await scope.getByRole('radio', { name: 'All occurrences' }).check();
  await animationsDone(page);
  expect(await accessibilityViolations(page)).toEqual([]);
  await scope.getByRole('button', { name: 'Apply' }).click();
  await expect(change).toBeHidden();
  await expect(page.getByRole('heading', { level: 1 })).toContainText('Weekly on-call duty (team)');
  await upcoming.first().getByRole('link').click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Weekly on-call duty (team)');
  await page.goBack();

  await page.getByRole('button', { name: 'Delete…' }).click();
  const remove = page.getByRole('dialog', { name: 'Which occurrences do you delete?' });
  await remove.getByRole('radio', { name: 'All occurrences' }).check();
  await remove.getByRole('button', { name: 'Delete', exact: true }).click();
  await expect(page).toHaveURL(new RegExp(`/nodes/${id}$`));
  await expect(card.getByText('No recurring task in this project.')).toBeVisible();
});

test('a fixed-time series is checked for overlaps, booked, loaded beyond the window and changed from a ticket', async ({ page }) => {
  test.setTimeout(120_000);
  const run = Date.now().toString(36).toUpperCase().slice(-5);
  const key = `RS${run}`;
  await signIn(page, adminEmail!, adminSecret!);
  await page.goto('/');
  const id = await project(page, key);
  const operator = `Slot operator ${run}`;
  const operatorId = await resource(page, operator);
  // The operator already reviews every day, 14:00–15:00.
  await dailySlot(page, key, id, operatorId, 'Architecture review', '14:00', '15:00');

  await page.goto(`/nodes/${id}`);
  const card = page.locator('app-series-card');
  await card.getByRole('button', { name: 'New recurring task' }).click();
  const dialog = page.getByRole('dialog');
  await animationsDone(page);
  await dialog.getByLabel('Title').fill('Monday on-call duty');
  // Monday only.
  const days = dialog.getByRole('group', { name: 'Days' });
  const monday = days.getByRole('button', { name: 'Monday', exact: true });
  if ((await monday.getAttribute('aria-pressed')) !== 'true') await monday.click();
  for (const day of ['Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday']) {
    const button = days.getByRole('button', { name: day, exact: true });
    if ((await button.getAttribute('aria-pressed')) === 'true') await button.click();
  }
  await expect(dialog.locator('.rule code')).toHaveText('FREQ=WEEKLY;BYDAY=MO');

  // A fixed time instead of the duration: Monday 14:00–18:00.
  await dialog.getByRole('switch', { name: 'Fixed time' }).click();
  await expect(dialog.getByLabel('Duration of an occurrence')).toHaveCount(0);
  const slot = dialog.locator('fieldset.slot');
  await expect(slot.locator('legend')).toHaveText('Monday');
  await slot.getByLabel('From').fill('14:00');
  await slot.getByLabel('To').fill('18:00');
  await expect(slot.locator('.slot-length')).toHaveText('4h');
  await dialog.getByPlaceholder('Add…').fill(operator);
  await page.getByRole('option', { name: operator }).click();

  // The preview names the overlapping review, on every Monday.
  const occurrences = dialog.locator('li.occurrence');
  await expect(occurrences.first().locator('.slot-time')).toHaveText('14:00 → 18:00');
  await expect(occurrences.first().locator('.over')).toHaveText('Overlaps “Architecture review”');
  await expect(dialog.locator('.slot-check .capacity-line')).toHaveText(/Time slots checked: \d+ conflicts\./);
  // The booked review is named by its ticket, at its time, with the resource.
  await expect(dialog.locator('.slot-check .conflicts li').first()).toContainText(
    new RegExp(`the slot 14:00–18:00 overlaps “${key}-\\d+ Architecture review” \\(.+\\) of ${operator}\\.`),
  );
  expect(await accessibilityViolations(page)).toEqual([]);

  // Moved after the review: no overlap left, created.
  await slot.getByLabel('From').fill('15:00');
  await expect(dialog.locator('.slot-check .capacity-line')).toHaveText(/Time slots checked: no overlap\./);
  await expect(occurrences.first().locator('.slot-time')).toHaveText('15:00 → 18:00');
  await expect(occurrences.first().locator('.over')).toHaveCount(0);
  await dialog.getByRole('button', { name: 'Create the series' }).click();
  await expect(dialog).toBeHidden();
  const series = card.locator('li.series', { hasText: 'Monday on-call duty' });
  await expect(series).toHaveCount(1);

  // Its page tells the fixed time; the worker creates its occurrence tickets.
  await series.getByRole('link', { name: 'Monday on-call duty' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toContainText('Monday on-call duty');
  await expect(page.locator('.details .fixed-time')).toHaveText(/Monday\s+15:00 → 18:00/);
  const upcoming = page.locator('section.occurrences').first().locator('tbody tr');
  await expect(async () => {
    await page.reload();
    await expect(upcoming.first()).toBeVisible({ timeout: 2_000 });
  }).toPass({ timeout: 30_000 });
  expect(await upcoming.count()).toBeGreaterThan(5);
  expect(await accessibilityViolations(page)).toEqual([]);
  const seriesUrl = page.url();

  // Beyond the 90-day window, no ticket yet: its load still counts, 3 h on a Monday.
  await page.goto(`/workload/heatmap?scale=day&date=${mondayAfter(120)}&resourceId=${operatorId}`);
  const item = page.locator('aside.panel li.item', { hasText: 'Monday on-call duty' });
  await expect(item).toBeVisible({ timeout: 15_000 });
  await expect(item.locator('.series-link')).toHaveText(/Recurring task/);
  await expect(item.locator('.hours')).toHaveText('3 h');
  expect(await accessibilityViolations(page)).toEqual([]);

  // From the second ticket: this one and the following ones move to 16:00–18:00.
  await page.goto(seriesUrl);
  await upcoming.nth(1).getByRole('link').first().click();
  await expect(page.locator('a.series-badge')).toContainText('Occurrence of “Monday on-call duty”');
  await page.getByRole('button', { name: 'Actions on the recurring series' }).click();
  await page.getByRole('menuitem', { name: 'Change the series…' }).click();
  const change = page.getByRole('dialog', { name: 'Change the recurring task' });
  await animationsDone(page);
  await change.locator('fieldset.slot').getByLabel('From').fill('16:00');
  await expect(change.locator('.slot-check .capacity-line')).toHaveText(/no overlap/);
  await change.getByRole('button', { name: 'Save the changes…' }).click();
  const scope = page.getByRole('dialog', { name: 'Which occurrences does the change apply to?' });
  await scope.getByRole('radio', { name: /^This one and the following ones/ }).check();
  await animationsDone(page);
  expect(await accessibilityViolations(page)).toEqual([]);
  await scope.getByRole('button', { name: 'Apply' }).click();
  await expect(change).toBeHidden();
  // The ticket now belongs to the series from its day on, at 16:00.
  await page.locator('a.series-badge').click();
  await expect(page.locator('.details .fixed-time')).toHaveText(/Monday\s+16:00 → 18:00/);
  // The earlier occurrences stay with the first one, at 15:00.
  await page.goto(seriesUrl);
  await expect(page.locator('.details .fixed-time')).toHaveText(/Monday\s+15:00 → 18:00/);
});
