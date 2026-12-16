/**
 * Requests on a portal, on the production stack, nothing mocked
 * (L13-US03): a requester opens a portal that needs an account, signs in
 * and comes back to it, submits a request with a file, finds it in My
 * requests; an agent comments on the ticket in the application, once
 * internally and once publicly; the requester sees only the public
 * comment, and replies. The portal pages are checked with axe at desktop
 * and mobile widths.
 *
 * The requester is the stack's second internal member: from the portal's
 * sign-in page, they go on to the organization's (external accounts are
 * covered by portal-accounts-stack.spec.ts).
 *
 * Runs with `just compose-e2e` only: deploy/tests/e2e.sh creates the admin
 * and the member, and passes E2E_ADMIN_EMAIL, E2E_ADMIN_SECRET,
 * E2E_NOTIFIED_EMAIL and E2E_NOTIFIED_SECRET.
 */
import { type Browser, type Page, expect, test } from '@playwright/test';

import { accessibilityViolations } from './fixtures';

const adminEmail = process.env['E2E_ADMIN_EMAIL'];
const adminSecret = process.env['E2E_ADMIN_SECRET'];
const requesterEmail = process.env['E2E_NOTIFIED_EMAIL'];
const requesterSecret = process.env['E2E_NOTIFIED_SECRET'];

test.skip(!adminEmail || !adminSecret || !requesterEmail || !requesterSecret, 'needs the compose stack (just compose-e2e)');

/** A browser of its own, in English. */
async function newPage(browser: Browser): Promise<Page> {
  const context = await browser.newContext();
  await context.addInitScript(() => localStorage.setItem('mlbpp.language', 'en'));
  return context.newPage();
}

/** Fills the application's sign-in page. */
async function signIn(page: Page, email: string, secret: string): Promise<void> {
  await page.getByLabel('Email').fill(email);
  await page.getByLabel('Password').fill(secret);
  await page.getByRole('button', { name: 'Sign in' }).click();
}

/** No accessibility violation on `page`, at desktop then mobile width. */
async function accessibleAtBothWidths(page: Page, label: string): Promise<void> {
  for (const viewport of [
    { width: 1280, height: 800 },
    { width: 390, height: 844 },
  ]) {
    await page.setViewportSize(viewport);
    // A menu fading out after a click would be measured half transparent.
    await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== 'running'));
    expect(await accessibilityViolations(page), `${label} at ${viewport.width}px`).toEqual([]);
  }
  await page.setViewportSize({ width: 1280, height: 800 });
}

/**
 * A project and a published portal on it that needs an account, with one
 * request type, through the API as the admin signed in on `admin`.
 */
async function portalWithARequestType(admin: Page, key: string, slug: string): Promise<void> {
  await admin.evaluate(
    async ({ key, slug }) => {
      const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
      const headers = { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken };
      const call = async (method: string, url: string, body: unknown, extra: Record<string, string> = {}) => {
        const response = await fetch(url, { method, headers: { ...headers, ...extra }, body: JSON.stringify(body) });
        if (!response.ok) throw new Error(`${method} ${url}: ${response.status} ${await response.text()}`);
        return response.json();
      };
      const project = await call('POST', '/api/v1/nodes', { type: 'project', name: `Project ${key}`, key });
      const portal = await call('POST', '/api/v1/portals', { name: `Support ${key}`, slug, projectId: project.id, visibility: 'authenticated' });
      const options = (await (await fetch(`/api/v1/portals/${portal.id}/request-type-options`)).json()) as {
        issueTypes: { id: string; offerable: boolean; fields: { builtin?: string | null; fieldId?: string | null; requiredByConfiguration: boolean }[] }[];
      };
      const issueType = options.issueTypes.find((t) => t.offerable)!;
      // Summary and description, and whatever the configuration requires.
      const fields = [
        { builtin: 'summary', required: true },
        { builtin: 'description', required: false },
        ...issueType.fields.filter((f) => f.fieldId && f.requiredByConfiguration).map((f) => ({ fieldId: f.fieldId, required: true })),
      ];
      await call('POST', `/api/v1/portals/${portal.id}/request-types`, {
        nameTranslations: { en: 'Report an incident', fr: 'Signaler un incident' },
        descriptionTranslations: { en: 'A service or a device does not work.' },
        icon: 'report',
        issueTypeId: issueType.id,
        fields,
      });
      await call('PUT', `/api/v1/portals/${portal.id}/publication`, { published: true }, { 'if-match': '*' });
    },
    { key, slug },
  );
}

test('a requester submits a request on a portal and follows it; the team answers publicly and internally', async ({ browser }) => {
  test.setTimeout(240_000);
  const run = Date.now().toString(36).toUpperCase().slice(-6);
  const key = `PR${run}`;
  const slug = `requests-${run.toLowerCase()}`;

  const admin = await newPage(browser);
  await admin.goto('/sign-in');
  await signIn(admin, adminEmail!, adminSecret!);
  await expect(admin.getByRole('heading', { level: 1 })).toHaveText('Home');
  await portalWithARequestType(admin, key, slug);

  // The requester opens the portal: an account is needed; signed in, they come back to it.
  const requester = await newPage(browser);
  await requester.goto(`/portal/${slug}`);
  await expect(requester.getByRole('heading', { name: 'Sign in to open this portal.' })).toBeVisible();
  await requester.locator('main').getByRole('link', { name: 'Sign in' }).click();
  // The portal's sign-in page is for external accounts: a member goes on to the organization's.
  await expect(requester).toHaveURL(new RegExp(`/portal/${slug}/sign-in\\?returnUrl=`));
  await requester.getByRole('link', { name: 'Sign in with your organization account' }).click();
  await expect(requester).toHaveURL(/\/sign-in\?returnUrl=%2Fportal%2F/);
  await signIn(requester, requesterEmail!, requesterSecret!);
  await expect(requester).toHaveURL(new RegExp(`/portal/${slug}$`));
  await expect(requester.getByRole('heading', { level: 1 })).toHaveText(`Support ${key}`);
  await expect(requester.getByRole('button', { name: /^Account: / })).toBeVisible();
  await accessibleAtBothWidths(requester, 'portal home');

  // A request, with a file.
  await requester.getByRole('link', { name: /Report an incident/ }).click();
  await expect(requester.getByRole('heading', { level: 1 })).toContainText('Report an incident');
  await requester.getByRole('textbox', { name: 'Summary' }).fill('The printer on floor 2 jams');
  await requester.getByRole('textbox', { name: 'Description' }).click();
  await requester.keyboard.type('Every print since this morning.');
  await requester.locator('input[type="file"]').setInputFiles({ name: 'error.txt', mimeType: 'text/plain', buffer: Buffer.from('paper jam in tray 2') });
  await expect(requester.locator('.file-name')).toHaveText(['error.txt']);
  await accessibleAtBothWidths(requester, 'request form');
  await requester.getByRole('button', { name: 'Send the request' }).click();
  await expect(requester).toHaveURL(new RegExp(`/portal/${slug}/requests/${key}-\\d+$`));
  const ticket = requester.url().split('/').pop()!;
  await expect(requester.getByRole('heading', { level: 1 })).toHaveText('The printer on floor 2 jams');
  await expect(requester.locator('main ui-status-chip')).toBeVisible();
  await expect(requester.locator('.side .file-name')).toHaveText(['error.txt']);

  // In My requests.
  await requester.getByRole('button', { name: /^Account: / }).click();
  await requester.getByRole('menuitem', { name: 'My requests' }).click();
  await expect(requester.getByRole('heading', { level: 1 })).toHaveText('My requests');
  const row = requester.getByRole('row', { name: new RegExp(ticket) });
  await expect(row).toContainText('The printer on floor 2 jams');
  await accessibleAtBothWidths(requester, 'my requests');

  // The agent answers in the application: once internally (the default), once publicly.
  await admin.goto(`/issues/${ticket}`);
  await expect(admin.getByRole('heading', { level: 1 })).toContainText('The printer on floor 2 jams');
  await admin.getByRole('tab', { name: /^Comments \(\d+\)$/ }).click();
  const comments = admin.locator('app-issue-comments');
  await comments.getByRole('textbox', { name: 'Add a comment' }).click();
  await admin.keyboard.type('Internal: the toner supplier is late.');
  await comments.getByRole('button', { name: 'Comment', exact: true }).click();
  await expect(comments.locator('.comment')).toHaveCount(1);
  await comments.getByRole('textbox', { name: 'Add a comment' }).click();
  await admin.keyboard.type('We are sending a technician.');
  await comments.locator('mat-button-toggle', { hasText: /^Public/ }).click();
  await comments.getByRole('button', { name: 'Comment', exact: true }).click();
  await expect(comments.locator('.comment')).toHaveCount(2);

  // The requester sees the public comment only, and replies.
  await row.getByRole('link', { name: ticket }).click();
  await expect(requester.getByRole('heading', { level: 1 })).toHaveText('The printer on floor 2 jams');
  const thread = requester.locator('main .comments');
  await expect(thread.locator('.comment')).toHaveCount(1);
  await expect(thread).toContainText('We are sending a technician.');
  await expect(requester.locator('main')).not.toContainText('toner supplier');
  await requester.getByRole('textbox', { name: 'Your reply' }).click();
  await requester.keyboard.type('Thank you!');
  await requester.getByRole('button', { name: 'Send', exact: true }).click();
  await expect(thread.locator('.comment')).toHaveCount(2);
  await expect(thread.locator('.comment.mine')).toContainText('Thank you!');
  await accessibleAtBothWidths(requester, 'request');

  // The team reads the reply, public, from the portal.
  await admin.reload();
  await admin.getByRole('tab', { name: /^Comments \(\d+\)$/ }).click();
  await expect(admin.locator('app-issue-comments .comment')).toHaveCount(3);
  await expect(admin.locator('app-issue-comments')).toContainText('Thank you!');
});
