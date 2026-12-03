/**
 * Recurring tasks on the production stack, nothing mocked (L11-US01): a
 * weekly on-call duty on Monday and Thursday is created from a project's
 * page; the dialog previews its rule and next occurrences, one occurrence
 * is removed, and the series shows on the project's page. The worker then
 * creates its occurrences as tickets (L11-US02), listed on the series'
 * page, each linking back to its series. With a resource and a duration,
 * the dialog checks the capacity over the series' horizon (L11-US03).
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

/** Through the API, as the admin signed in on `page`: a generic resource named `name`. */
async function resource(page: Page, name: string): Promise<void> {
  await page.evaluate(async (name) => {
    const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
    const response = await fetch('/api/v1/resources', {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'accept-language': 'en', 'x-csrf-token': session.csrfToken },
      body: JSON.stringify({ kind: 'generic', displayName: name }),
    });
    if (response.status >= 300) throw new Error(`resource: ${response.status} ${await response.text()}`);
  }, name);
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
