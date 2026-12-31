/**
 * The heatmap in real time on the production stack, nothing mocked
 * (L18-US02): two sessions side by side. One looks at a team's week with a
 * cell open and the focus in the table; the other assigns a ticket, then
 * declares a leave, then removes the assignment. The first sees each change
 * within seconds, without a reload: the panel stays open, the focus where
 * it was.
 *
 * Everything is created for the run. Runs with `just compose-e2e` only:
 * deploy/tests/e2e.sh creates the admin and passes E2E_ADMIN_EMAIL and
 * E2E_ADMIN_SECRET.
 */
import { type Browser, type Page, expect, test } from '@playwright/test';

import { accessibilityViolations } from './fixtures';

const adminEmail = process.env['E2E_ADMIN_EMAIL'];
const adminSecret = process.env['E2E_ADMIN_SECRET'];

test.skip(!adminEmail || !adminSecret, 'needs the compose stack (just compose-e2e)');

const DAY = 86_400_000;
const iso = (time: number) => new Date(time).toISOString().slice(0, 10);

/** The Monday after today (UTC). */
function nextMonday(): number {
  const now = new Date();
  const today = Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate());
  return today + (7 - ((new Date(today).getUTCDay() + 6) % 7)) * DAY;
}

/** A session of its own, signed in as the admin. */
async function signIn(browser: Browser): Promise<Page> {
  const context = await browser.newContext();
  await context.addInitScript(() => localStorage.setItem('mlbpp.language', 'en'));
  const page = await context.newPage();
  await page.goto('/sign-in');
  await page.getByLabel('Email').fill(adminEmail!);
  await page.getByLabel('Password').fill(adminSecret!);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Home');
  return page;
}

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

test('a heatmap left open follows what another session changes', async ({ browser }) => {
  test.setTimeout(120_000);
  const stamp = Date.now();
  const project = `HL${String(stamp).slice(-6)}`;
  const name = `E2E Live ${stamp}`;
  const monday = nextMonday();

  const viewer = await signIn(browser);
  const editor = await signIn(browser);
  const names = { fr: name, en: name };
  const calendar = await call<{ id: string }>(editor, 'POST', '/api/v1/calendars', { nameTranslations: names, holidaySet: 'none' });
  const team = await call<{ id: string }>(editor, 'POST', '/api/v1/teams', { nameTranslations: names });
  const person = await call<{ id: string }>(editor, 'POST', '/api/v1/resources', { kind: 'person', displayName: name, calendarId: calendar.id });
  await call(editor, 'POST', `/api/v1/resources/${person.id}/capacity-patterns`, {
    effectiveFrom: '2000-01-03',
    minutes: [420, 420, 420, 420, 420, 0, 0],
  });
  await call(editor, 'PUT', `/api/v1/teams/${team.id}/members/${person.id}`);
  await call(editor, 'POST', '/api/v1/nodes', { type: 'project', name: `Live ${project}`, key: project });
  const form = await call<{ types: { id: string; key: string }[] }>(editor, 'GET', `/api/v1/projects/${project}/issue-form`);
  const story = form.types.find((type) => type.key === 'story');
  await call(editor, 'POST', `/api/v1/projects/${project}/issues`, { summary: 'Checkout page', typeId: story?.id, priority: 'medium' });

  // The first session: that week, the cell open, the focus on it.
  await viewer.goto(`/workload/heatmap?scale=week&date=${iso(monday)}&teamId=${team.id}`);
  await viewer.getByRole('radio', { name: 'Table' }).or(viewer.getByRole('button', { name: 'Table' })).first().click();
  const cell = viewer.locator('tr.mat-mdc-row', { hasText: name }).locator('td').first().getByRole('button');
  await cell.click();
  const panel = viewer.locator('aside.panel');
  await expect(panel.locator('h2')).toHaveText(name);
  await expect(panel.locator('.items .empty')).toBeVisible();
  await cell.focus();
  // Lost if the page were loaded again.
  await viewer.evaluate(() => document.body.setAttribute('data-kept', ''));
  const kept = async () => {
    await expect(viewer.locator('body[data-kept]')).toHaveCount(1);
    await expect(panel.locator('h2')).toHaveText(name);
    await expect(cell).toBeFocused();
  };

  // Assigned: 17 h 30 min of the 35 h.
  const assignment = await call<{ id: string }>(editor, 'POST', `/api/v1/issues/${project}-1/assignments`, {
    resourceId: person.id,
    segments: [{ start: iso(monday), end: iso(monday + 4 * DAY), mode: 'percentage', value: 50 }],
  });
  await expect(cell).toContainText('17 h 30 min planned for 35 h available', { timeout: 20_000 });
  await expect(panel.locator('.issue-key')).toHaveText([`${project}-1`]);
  await kept();

  // Away on Monday: neither its capacity nor its load.
  await call(editor, 'POST', `/api/v1/resources/${person.id}/absences`, { kind: 'leave', start: iso(monday), end: iso(monday) });
  await expect(cell).toContainText('14 h planned for 28 h available', { timeout: 20_000 });
  await kept();

  // Removed: nothing left.
  await call(editor, 'DELETE', `/api/v1/assignments/${assignment.id}`);
  await expect(cell).toContainText('0 h planned for 28 h available', { timeout: 20_000 });
  await expect(panel.locator('.items .empty')).toBeVisible();
  await kept();
  expect(await accessibilityViolations(viewer), 'heatmap read again').toEqual([]);

  await viewer.context().close();
  await editor.context().close();
});
