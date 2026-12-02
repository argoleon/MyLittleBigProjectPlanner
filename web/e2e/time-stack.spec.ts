/**
 * Time logging on the production stack, nothing mocked (L10-US01): 1h30 is
 * logged on a ticket from its page with a comment, then shows in its Time
 * spent tab, its details and its Activity tab; the entry is changed to 2 h,
 * then deleted. Remaining work (L10-US02). "My time" (L10-US03): the
 * week's entries by day, one changed from the list, then deleted.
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

/** Through the API, as the admin signed in on `page`: the project `key` with one story. */
async function project(page: Page, key: string): Promise<void> {
  await page.evaluate(async (key) => {
    const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
    const headers = { 'content-type': 'application/json', 'accept-language': 'en', 'x-csrf-token': session.csrfToken };
    const post = async (url: string, body: object, extra: Record<string, string> = {}) => {
      const response = await fetch(url, { method: 'POST', headers: { ...headers, ...extra }, body: JSON.stringify(body) });
      if (response.status >= 300) throw new Error(`${url}: ${response.status} ${await response.text()}`);
      return (await response.json()) as { id: string };
    };
    await post('/api/v1/nodes', { type: 'project', name: `Time project ${key}`, key });
    const form = (await (await fetch(`/api/v1/projects/${key}/issue-form`)).json()) as { types: { id: string; key: string }[] };
    const story = form.types.find((type) => type.key === 'story');
    await post(`/api/v1/projects/${key}/issues`, { summary: 'Migrate to OIDC', typeId: story?.id, priority: 'medium' }, { 'idempotency-key': crypto.randomUUID() });
  }, key);
}

/** Waits for the dialogs to finish opening: axe reads colors mid-fade otherwise. */
async function animationsDone(page: Page) {
  await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== 'running'));
}

test('time is logged on a ticket, shown with its time spent, changed and deleted', async ({ page }) => {
  test.setTimeout(90_000);
  // Unique per run: the stack keeps its data.
  const run = Date.now().toString(36).toUpperCase().slice(-5);
  const key = `TT${run}`;
  await signIn(page, adminEmail!, adminSecret!);
  await page.goto('/');
  await project(page, key);

  await page.goto(`/issues/${key}-1`);
  await expect(page.getByRole('tab', { name: 'Time spent (0 h)' })).toBeVisible();
  await page.getByRole('button', { name: 'Log time' }).first().click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { name: 'Log time' })).toBeVisible();
  // The dialog focuses its first field once open: typed text would land there otherwise.
  await animationsDone(page);
  await dialog.getByLabel('Duration').fill('1h30');
  await dialog.getByLabel('Comment').fill('OIDC client set up in staging');
  await expect(dialog.locator('.spent')).toContainText('Time spent on this ticket once saved: 1 h 30 min');
  expect(await accessibilityViolations(page)).toEqual([]);
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toBeHidden();

  // The time spent, in the tab, the details and the history.
  const tab = page.getByRole('tab', { name: 'Time spent (1 h 30 min)' });
  await expect(tab).toBeVisible();
  await expect(page.locator('.detail.time-spent dd')).toHaveText('1 h 30 min');
  await tab.click();
  const entry = page.locator('app-issue-time li.entry');
  await expect(entry).toHaveCount(1);
  await expect(entry.locator('.minutes')).toHaveText('1 h 30 min');
  await expect(entry.locator('.comment')).toHaveText('OIDC client set up in staging');
  expect(await accessibilityViolations(page)).toEqual([]);
  await page.getByRole('tab', { name: 'Activity' }).click();
  await expect(page.locator('app-issue-activity')).toContainText('logged 1 h 30 min');

  // Changed to 2 h.
  await page.getByRole('tab', { name: /^Time spent/ }).click();
  await entry.getByRole('button', { name: /^Change the time/ }).click();
  await expect(dialog.getByRole('heading', { name: 'Change the time logged' })).toBeVisible();
  await animationsDone(page);
  await dialog.getByLabel('Duration').fill('2h');
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toBeHidden();
  await expect(entry.locator('.minutes')).toHaveText('2 h');
  await expect(page.getByRole('tab', { name: 'Time spent (2 h)' })).toBeVisible();

  // Deleted.
  await entry.getByRole('button', { name: /^Delete the time/ }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Delete' }).click();
  await expect(page.locator('app-issue-time .empty')).toHaveText('No time logged yet.');
  await expect(page.getByRole('tab', { name: 'Time spent (0 h)' })).toBeVisible();
  await expect(page.locator('.detail.time-spent dd')).toHaveText('0 h');
});

test('remaining work is re-estimated in place, then suggested and set while logging time', async ({ page }) => {
  test.setTimeout(90_000);
  const run = Date.now().toString(36).toUpperCase().slice(-5);
  const key = `RW${run}`;
  await signIn(page, adminEmail!, adminSecret!);
  await page.goto('/');
  await project(page, key);

  // 10 h left, set in the details.
  await page.goto(`/issues/${key}-1`);
  const remaining = page.locator('.detail.remaining dd');
  await expect(remaining.locator('.value')).toHaveText('—');
  await remaining.getByRole('button', { name: 'Re-estimate the remaining work' }).click();
  const field = remaining.getByRole('textbox', { name: 'Remaining work' });
  await field.fill('10h');
  expect(await accessibilityViolations(page)).toEqual([]);
  await field.press('Enter');
  await expect(remaining.locator('.value')).toHaveText('10 h');

  // 3 h logged: 7 h suggested, changed to 6 h.
  await page.getByRole('button', { name: 'Log time' }).first().click();
  const dialog = page.getByRole('dialog');
  await animationsDone(page);
  await dialog.getByLabel('Duration').fill('3h');
  const suggested = dialog.getByRole('textbox', { name: 'Remaining work' });
  await expect(suggested).toHaveValue('7h');
  await suggested.fill('6h');
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toBeHidden();
  await expect(remaining.locator('.value')).toHaveText('6 h');
  await page.getByRole('tab', { name: 'Activity' }).click();
  await expect(page.locator('app-issue-activity')).toContainText('Remaining work');
});

test('"My time" lists the week by day, and changes an entry from the list', async ({ page }) => {
  test.setTimeout(90_000);
  const run = Date.now().toString(36).toUpperCase().slice(-5);
  const key = `MT${run}`;
  await signIn(page, adminEmail!, adminSecret!);
  await page.goto('/');
  await project(page, key);

  // 1h30 logged today on the ticket.
  await page.goto(`/issues/${key}-1`);
  await page.getByRole('button', { name: 'Log time' }).first().click();
  const dialog = page.getByRole('dialog');
  await animationsDone(page);
  await dialog.getByLabel('Duration').fill('1h30');
  await dialog.getByLabel('Comment').fill('Week review');
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toBeHidden();

  // In "My time", under today, with the week's totals.
  await page.getByRole('link', { name: 'My time' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('My time');
  await expect(page.getByRole('heading', { level: 2 })).toContainText(/Week \d+: /);
  await expect(page.locator('.totals .total')).toContainText('Week total:');
  await expect(page.locator('.totals .billable-total')).toContainText('Billable:');
  const row = page.locator('tr.entry-row', { has: page.getByRole('link', { name: `${key}-1` }) });
  await expect(row).toHaveCount(1);
  await expect(row.locator('.minutes')).toHaveText('1 h 30 min');
  await expect(row.locator('.comment')).toHaveText('Week review');
  await expect(page.locator('tr.day-row').last()).toBeVisible();
  expect(await accessibilityViolations(page)).toEqual([]);

  // Changed to 2 h from the list: the row, then the ticket's time spent.
  await row.getByRole('button', { name: `Change the time logged on ${key}-1`, exact: false }).click();
  await expect(dialog.getByRole('heading', { name: 'Change the time logged' })).toBeVisible();
  await expect(dialog.locator('.spent')).toContainText('1 h 30 min');
  await animationsDone(page);
  await dialog.getByLabel('Duration').fill('2h');
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toBeHidden();
  await expect(row.locator('.minutes')).toHaveText('2 h');

  // The previous week, then back to this one.
  await page.getByRole('button', { name: 'Previous week' }).click();
  await expect(page).toHaveURL(/\/time\?week=\d{4}-\d{2}-\d{2}$/);
  await expect(row).toHaveCount(0);
  await page.getByRole('button', { name: 'This week' }).click();
  await expect(page).toHaveURL(/\/time$/);
  await expect(row.locator('.minutes')).toHaveText('2 h');

  await row.getByRole('link', { name: `${key}-1` }).click();
  await expect(page.getByRole('tab', { name: 'Time spent (2 h)' })).toBeVisible();

  // Deleted from "My time": the stack keeps its data, and a day holds 24 h.
  await page.goBack();
  await row.getByRole('button', { name: `Delete the time logged on ${key}-1`, exact: false }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Delete' }).click();
  await expect(row).toHaveCount(0);
});
