/**
 * The multi-project Gantt on the production stack, nothing mocked
 * (L12-US02): the tenant admin builds a program of two projects with dated
 * tickets, one blocking another across the projects; the program's page
 * leads to its Gantt, which shows each project above its tickets beside
 * the timeline; the scale goes in the address, and the Gantt opens again
 * on the last query.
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

/**
 * Through the API, as the admin signed in on `page`: the program `program`
 * with the projects `projects` under it, two dated tasks in each, the first
 * task of the first project blocking the second task of the second one.
 * The program's id.
 */
async function build(page: Page, program: string, projects: readonly string[]): Promise<string> {
  return page.evaluate(
    async ({ program, projects }) => {
      const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
      const headers = { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken };
      const post = async (path: string, body: object, extra: Record<string, string> = {}) => {
        const response = await fetch(path, { method: 'POST', headers: { ...headers, ...extra }, body: JSON.stringify(body) });
        if (response.status !== 201) throw new Error(`${path}: ${response.status} ${await response.text()}`);
        return (await response.json()) as { id: string; key: string };
      };
      const top = await post('/api/v1/nodes', { type: 'program', name: `Program ${program}`, key: program });
      for (const [n, key] of projects.entries()) {
        await post('/api/v1/nodes', { type: 'project', name: `Project ${key}`, key, parentId: top.id });
        const form = (await (await fetch(`/api/v1/projects/${key}/issue-form`)).json()) as { types: { id: string; key: string }[] };
        const task = form.types.find((type) => type.key === 'task');
        for (const [i, dates] of [
          ['2027-03-01', '2027-03-12'],
          ['2027-03-15', '2027-03-26'],
        ].entries()) {
          await post(
            `/api/v1/projects/${key}/issues`,
            { summary: `Step ${i + 1} of ${key}`, typeId: task?.id, startDate: dates[0], dueDate: dates[1] },
            { 'idempotency-key': crypto.randomUUID() },
          );
        }
        if (n === 1) await post(`/api/v1/issues/${projects[0]}-1/links`, { relation: 'blocks', issue: `${key}-2` });
      }
      return top.id;
    },
    { program, projects: [...projects] },
  );
}

test('a program’s Gantt shows each of its projects above its tickets, at the scale chosen', async ({ page }) => {
  test.setTimeout(120_000);
  // Unique per run: the stack keeps its data.
  const run = Date.now().toString(36).toUpperCase().slice(-5);
  const program = `PG-${run}`;
  const [first, second] = [`GA${run}`, `GB${run}`];
  await signIn(page, adminEmail!, adminSecret!);
  await page.goto('/');
  const id = await build(page, program, [first, second]);

  await page.goto(`/nodes/${id}`);
  await page.getByRole('link', { name: 'Program Gantt' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Gantt');
  await expect(page.getByRole('combobox', { name: 'Query' })).toHaveValue(`project IN descendantsOf("${program}") ORDER BY start`);
  await expect(page.getByRole('status').filter({ hasText: '2 projects · 4 tickets' })).toBeVisible();
  const table = page.getByRole('table', { name: 'Tickets of the Gantt' });
  await expect(table.locator('.body [role="row"] .key')).toHaveText([first, `${first}-1`, `${first}-2`, second, `${second}-1`, `${second}-2`]);
  await expect(table.getByRole('row', { name: new RegExp(`${second}-2`) })).toContainText('Mar 15');
  await expect(page.getByRole('region', { name: 'Timeline' })).toBeVisible();
  expect(await accessibilityViolations(page)).toEqual([]);

  await page.getByRole('radio', { name: 'Month' }).click();
  await expect(page).toHaveURL(/scale=month/);
  await expect(page.getByRole('radio', { name: 'Month' })).toBeChecked();

  // The Gantt opens again on the last query.
  await page.getByRole('link', { name: 'Home' }).click();
  await page.getByRole('link', { name: 'Gantt' }).click();
  await expect(page.getByRole('combobox', { name: 'Query' })).toHaveValue(`project IN descendantsOf("${program}") ORDER BY start`);
  await expect(table.locator('.body [role="row"]')).toHaveCount(6);

  await table.getByRole('link', { name: `${first}-1` }).click();
  await expect(page).toHaveURL(new RegExp(`/issues/${first}-1$`));
});
