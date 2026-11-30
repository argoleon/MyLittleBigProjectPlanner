/**
 * Versions and releases on the production stack, nothing mocked
 * (L09-US06): versions 2.1 and 2.2 are created on a project's page, a
 * ticket is set to 2.1 from its page and found by `fixVersion = "2.1"`;
 * 2.1 is released with its open tickets moved to 2.2, and its release notes
 * list its done ticket by type.
 *
 * Runs with `just compose-e2e` only: deploy/tests/e2e.sh creates the admin
 * and passes E2E_ADMIN_EMAIL and E2E_ADMIN_SECRET.
 */
import { type Locator, type Page, expect, test } from '@playwright/test';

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
 * with three stories, the first one done; the project's id.
 */
async function project(page: Page, key: string): Promise<string> {
  return page.evaluate(async (key) => {
    const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
    const headers = { 'content-type': 'application/json', 'accept-language': 'en', 'x-csrf-token': session.csrfToken };
    const post = async (url: string, body: object, extra: Record<string, string> = {}) => {
      const response = await fetch(url, { method: 'POST', headers: { ...headers, ...extra }, body: JSON.stringify(body) });
      if (response.status >= 300) throw new Error(`${url}: ${response.status} ${await response.text()}`);
      return (await response.json()) as { id: string; key: string };
    };
    const node = await post('/api/v1/nodes', { type: 'project', name: `Release project ${key}`, key });
    const form = (await (await fetch(`/api/v1/projects/${key}/issue-form`)).json()) as { types: { id: string; key: string }[] };
    const story = form.types.find((type) => type.key === 'story');
    for (const summary of ['Sign in with Entra ID', 'MFA policy per organisation', 'Passkeys']) {
      await post(`/api/v1/projects/${key}/issues`, { summary, typeId: story?.id, priority: 'medium' }, { 'idempotency-key': crypto.randomUUID() });
    }
    for (const name of ['Start', 'Send to review', 'Validate']) {
      const offered = (await (await fetch(`/api/v1/issues/${key}-1/transitions`, { headers })).json()) as { id: string; name: string }[];
      await post(`/api/v1/issues/${key}-1/transitions`, { transitionId: offered.find((offer) => offer.name === name)?.id }, { 'if-match': '*' });
    }
    return node.id;
  }, key);
}

async function search(page: Page, query: string): Promise<string[]> {
  return page.evaluate(async (query) => {
    const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
    const response = await fetch('/api/v1/search', {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken },
      body: JSON.stringify({ query }),
    });
    const page = (await response.json()) as { items: { key: string }[] };
    return page.items.map((item) => item.key).sort();
  }, query);
}

/** Waits for the dialogs to finish opening: axe reads colors mid-fade otherwise. */
async function animationsDone(page: Page) {
  await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== 'running'));
}

function row(page: Page, name: string): Locator {
  return page.locator('app-versions-card tr[mat-row]', { has: page.locator('.name', { hasText: new RegExp(`^${name}$`) }) });
}

async function newVersion(page: Page, name: string) {
  await page.locator('app-versions-card').getByRole('button', { name: 'New version' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByLabel('Name').fill(name);
  await dialog.getByRole('button', { name: 'Create' }).click();
  await expect(row(page, name)).toBeVisible();
}

test('versions are created, set on tickets, released with open tickets moved, and their notes generated', async ({ page }) => {
  test.setTimeout(120_000);
  // Unique per run: the stack keeps its data.
  const run = Date.now().toString(36).toUpperCase().slice(-5);
  const key = `VR${run}`;
  await signIn(page, adminEmail!, adminSecret!);
  await page.goto('/');
  const id = await project(page, key);

  // Two versions, on the project's page.
  await page.goto(`/nodes/${id}`);
  await expect(page.locator('app-versions-card .empty')).toHaveText('No version yet.');
  await newVersion(page, '2.1');
  await newVersion(page, '2.2');
  await expect(row(page, '2.1').locator('ui-status-chip')).toContainText('Planned');

  // The three tickets in 2.1, from their pages.
  for (const n of [1, 2, 3]) {
    await page.goto(`/issues/${key}-${n}`);
    await page.getByRole('button', { name: 'Change the fix versions' }).click();
    const dialog = page.getByRole('dialog');
    await dialog.getByRole('option', { name: '2.1' }).click();
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(page.locator('.fix-versions .versions')).toHaveText('2.1');
  }
  expect(await accessibilityViolations(page)).toEqual([]);
  expect(await search(page, `project = ${key} AND fixVersion = "2.1"`)).toEqual([`${key}-1`, `${key}-2`, `${key}-3`]);

  // 2.1 released, its two open tickets moved to 2.2.
  await page.goto(`/nodes/${id}`);
  await expect(row(page, '2.1').locator('.count')).toHaveText('1 / 3 tickets');
  await row(page, '2.1').getByRole('button', { name: 'Actions on 2.1' }).click();
  await page.getByRole('menuitem', { name: 'Release' }).click();
  const release = page.getByRole('dialog');
  await expect(release.locator('.summary')).toHaveText('1 tickets done, 2 open.');
  await animationsDone(page);
  expect(await accessibilityViolations(page)).toEqual([]);
  await release.getByRole('button', { name: 'Release' }).click();
  await expect(row(page, '2.1').locator('ui-status-chip')).toContainText('Released');
  await expect(row(page, '2.1').locator('.count')).toHaveText('1 / 1 tickets');
  await expect(row(page, '2.2').locator('.count')).toHaveText('0 / 2 tickets');
  expect(await search(page, `project = ${key} AND fixVersion = "2.2"`)).toEqual([`${key}-2`, `${key}-3`]);

  // Its release notes: the done story, by type.
  await row(page, '2.1').getByRole('button', { name: 'Release notes' }).click();
  const notes = page.getByRole('dialog');
  await expect(notes.locator('.group-title')).toHaveText(['Story']);
  await expect(notes.locator('.notes-list li')).toHaveText([`Sign in with Entra ID (${key}-1)`]);
  await animationsDone(page);
  expect(await accessibilityViolations(page)).toEqual([]);
});
