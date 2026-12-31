/**
 * The home page on the production stack, nothing mocked (L18-US03): the
 * admin lands on Home, nothing chosen; creates their home page in one step,
 * opens a late ticket from it; then chooses another dashboard, still shown
 * at the next visit.
 *
 * The home page is put back to none at the end. Runs with
 * `just compose-e2e` only: deploy/tests/e2e.sh creates the admin and passes
 * E2E_ADMIN_EMAIL and E2E_ADMIN_SECRET.
 */
import { type Page, expect, test } from '@playwright/test';

import { accessibilityViolations } from './fixtures';

const adminEmail = process.env['E2E_ADMIN_EMAIL'];
const adminSecret = process.env['E2E_ADMIN_SECRET'];

test.skip(!adminEmail || !adminSecret, 'needs the compose stack (just compose-e2e)');

/** Calls the API as the member signed in on `page`; what it answers. */
async function call<T>(page: Page, method: string, path: string, body?: object): Promise<T> {
  return page.evaluate(
    async ({ method, path, body }) => {
      const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
      const headers: Record<string, string> = { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken };
      if (method === 'DELETE') headers['if-match'] = '*';
      if (method === 'POST') headers['idempotency-key'] = crypto.randomUUID();
      const response = await fetch(path, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
      if (response.status >= 300) throw new Error(`${method} ${path}: ${response.status} ${await response.text()}`);
      return response.status === 204 ? null : response.json();
    },
    { method, path, body },
  ) as Promise<T>;
}

test('a member creates their home page, opens a late ticket from it, then chooses another dashboard', async ({ page }) => {
  test.setTimeout(90_000);
  const stamp = Date.now();
  const project = `HM${String(stamp).slice(-6)}`;
  const other = `E2E Home ${stamp}`;

  await page.context().addInitScript(() => localStorage.setItem('mlbpp.language', 'en'));
  await page.goto('/sign-in');
  await page.getByLabel('Email').fill(adminEmail!);
  await page.getByLabel('Password').fill(adminSecret!);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Home');

  // A late ticket of theirs, the most urgent; no home page.
  await call(page, 'PUT', '/api/v1/dashboards/home', { dashboardId: null });
  await call(page, 'POST', '/api/v1/nodes', { type: 'project', name: `Home ${project}`, key: project });
  const form = await call<{ types: { id: string; key: string }[] }>(page, 'GET', `/api/v1/projects/${project}/issue-form`);
  const { account } = await call<{ account: { id: string } }>(page, 'GET', '/api/v1/auth/session');
  await call(page, 'POST', `/api/v1/projects/${project}/issues`, {
    summary: `Late ${stamp}`,
    typeId: form.types.find((type) => type.key === 'story')?.id,
    priority: 'highest',
    assigneeId: account.id,
    startDate: '2026-01-05',
    dueDate: '2026-01-09',
  });

  await page.goto('/');
  await expect(page.getByRole('heading', { name: 'Choose your home page' })).toBeVisible();
  expect(await accessibilityViolations(page), 'no home page').toEqual([]);
  await page.getByRole('button', { name: 'Create my home page' }).click();
  const tickets = page.locator('app-my-tickets-gadget');
  await expect(tickets.locator('.ticket').first()).toBeVisible();
  expect(await accessibilityViolations(page), 'home page').toEqual([]);

  const { homeId: created } = await call<{ homeId: string }>(page, 'GET', '/api/v1/dashboards');
  const second = await call<{ id: string }>(page, 'POST', '/api/v1/dashboards', { name: other });
  try {
    // The late ticket, opened from Home.
    await tickets.getByRole('link', { name: `${project}-1`, exact: true }).click();
    await expect(page).toHaveURL(new RegExp(`/issues/${project}-1$`));

    // Another dashboard, from the selector; still there at the next visit.
    // (Its own page would make it the one viewed last, which another spec
    // running alongside checks for the same member.)
    await page.goto('/');
    const selector = page.getByRole('combobox', { name: 'Dashboard shown here' });
    await expect(selector).toContainText('My home page');
    await selector.click();
    await page.getByRole('option', { name: other }).click();
    await expect(page.getByRole('link', { name: 'Open the dashboard' })).toHaveAttribute('href', `/dashboards/${second.id}`);
    await page.reload();
    await expect(selector).toContainText(other);
    await expect(page.getByText('Open the dashboard to add gadgets to it.')).toBeVisible();
  } finally {
    // The one chosen goes with its dashboard.
    await call(page, 'DELETE', `/api/v1/dashboards/${second.id}`);
    await call(page, 'DELETE', `/api/v1/dashboards/${created}`);
  }
  await page.goto('/');
  await expect(page.getByRole('heading', { name: 'Choose your home page' })).toBeVisible();
});
