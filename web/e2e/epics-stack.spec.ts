/**
 * Epic progress on the production stack, nothing mocked (L09-US07): an
 * epic with three stories, one done, shows a third done on its page; a
 * Scrum board's backlog shows it with its progress and filters its tickets
 * by it.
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
 * Through the API, as the admin signed in on `page`: the project `key`
 * with an epic (`key`-1) and three stories under it, the first one done,
 * and a story under no epic; a Scrum board on its stories. The board's id.
 */
async function planned(page: Page, key: string): Promise<string> {
  return page.evaluate(async (key) => {
    const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
    const headers = { 'content-type': 'application/json', 'accept-language': 'en', 'x-csrf-token': session.csrfToken };
    const post = async (url: string, body: object, extra: Record<string, string> = {}) => {
      const response = await fetch(url, { method: 'POST', headers: { ...headers, ...extra }, body: JSON.stringify(body) });
      if (response.status >= 300) throw new Error(`${url}: ${response.status} ${await response.text()}`);
      return (await response.json()) as { id: string };
    };
    const node = await post('/api/v1/nodes', { type: 'project', name: `Epic project ${key}`, key });
    const form = (await (await fetch(`/api/v1/projects/${key}/issue-form`)).json()) as { types: { id: string; key: string }[] };
    const typeOf = (wanted: string) => form.types.find((type) => type.key === wanted)?.id;
    const create = (summary: string, type: string, parentId?: string) =>
      post(`/api/v1/projects/${key}/issues`, { summary, typeId: typeOf(type), priority: 'medium', parentId }, { 'idempotency-key': crypto.randomUUID() });
    const epic = await create('Unified authentication', 'epic');
    for (const summary of ['Sign in with Entra ID', 'MFA policy', 'Passkeys']) await create(summary, 'story', epic.id);
    await create('Directory export', 'story');
    for (const name of ['Start', 'Send to review', 'Validate']) {
      const offered = (await (await fetch(`/api/v1/issues/${key}-2/transitions`, { headers })).json()) as { id: string; name: string }[];
      await post(`/api/v1/issues/${key}-2/transitions`, { transitionId: offered.find((offer) => offer.name === name)?.id }, { 'if-match': '*' });
    }
    const board = await post('/api/v1/boards', { nodeId: node.id, name: `Scrum ${key}`, kind: 'scrum', filter: `project = ${key} AND type != epic` });
    return board.id;
  }, key);
}

test('an epic shows its progress on its page and filters the backlog of a Scrum board', async ({ page }) => {
  test.setTimeout(120_000);
  // Unique per run: the stack keeps its data.
  const run = Date.now().toString(36).toUpperCase().slice(-5);
  const key = `EP${run}`;
  await signIn(page, adminEmail!, adminSecret!);
  await page.goto('/');
  const board = await planned(page, key);

  // On its page: a third done.
  await page.goto(`/issues/${key}-1`);
  const progress = page.locator('.card.progress');
  await expect(progress.locator('.progress-summary')).toHaveText('33% done: 1 of 3 tickets, those of projects you may see.');
  await expect(progress.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '33');
  expect(await accessibilityViolations(page)).toEqual([]);

  // In the backlog: the epic with its progress, filtering the tickets.
  await page.goto(`/boards/${board}`);
  const backlog = page.locator('app-backlog .list.backlog');
  await expect(backlog.locator('.key')).toHaveCount(3);
  await expect(page.locator('.epic-filter')).toHaveText(['Unified authentication']);
  await expect(page.locator('.epic-count')).toHaveText(['1 / 3']);
  expect(await accessibilityViolations(page)).toEqual([]);
  await page.getByRole('button', { name: 'Show only the tickets of Unified authentication' }).click();
  await expect(backlog.locator('.key')).toHaveCount(2);
  await expect(page.locator('.epics-filter')).toContainText('Tickets of Unified authentication only.');
  await page.getByRole('button', { name: 'Show every ticket' }).click();
  await expect(backlog.locator('.key')).toHaveCount(3);
});
