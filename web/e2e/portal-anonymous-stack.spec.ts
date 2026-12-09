/**
 * Requests without an account on a portal, on the production stack,
 * nothing mocked (L13-US05): a visitor sends a request on a public portal
 * with anonymous access, giving only an email (the browser solves the
 * proof-of-work captcha); the worker emails a tracking link (read back
 * from Mailpit). The team sees the requester's email on the ticket and
 * answers publicly; through the link, the requester reads the answer and
 * replies. A tampered link opens nothing. The portal pages are checked with
 * axe at desktop and mobile widths.
 *
 * Runs with `just compose-e2e` only: deploy/tests/e2e.sh creates the admin
 * and passes E2E_ADMIN_EMAIL, E2E_ADMIN_SECRET and E2E_MAILPIT_URL.
 */
import { type APIRequestContext, type Browser, type Page, expect, test } from '@playwright/test';

import { accessibilityViolations } from './fixtures';

const adminEmail = process.env['E2E_ADMIN_EMAIL'];
const adminSecret = process.env['E2E_ADMIN_SECRET'];
const mailpit = process.env['E2E_MAILPIT_URL'];

test.skip(!adminEmail || !adminSecret || !mailpit, 'needs the compose stack (just compose-e2e)');

/** A browser of its own, in English. */
async function newPage(browser: Browser): Promise<Page> {
  const context = await browser.newContext();
  await context.addInitScript(() => localStorage.setItem('mlbpp.language', 'en'));
  return context.newPage();
}

/** No accessibility violation on `page`, at desktop then mobile width. */
async function accessibleAtBothWidths(page: Page, label: string): Promise<void> {
  for (const viewport of [
    { width: 1280, height: 800 },
    { width: 390, height: 844 },
  ]) {
    await page.setViewportSize(viewport);
    expect(await accessibilityViolations(page), `${label} at ${viewport.width}px`).toEqual([]);
  }
  await page.setViewportSize({ width: 1280, height: 800 });
}

/** The token of the first email to `to` holding a tracking link. */
async function trackingToken(catcher: APIRequestContext, to: string): Promise<string> {
  let token: string | undefined;
  await expect
    .poll(
      async () => {
        const search = await (
          await catcher.get('/api/v1/search', { params: { query: `to:"${to}"` } })
        ).json();
        for (const { ID: id } of (search.messages ?? []) as { ID: string }[]) {
          const message = await (await catcher.get(`/api/v1/message/${id}`)).json();
          token = /\/track\?token=([A-Za-z0-9_-]+)/.exec(message.Text as string)?.[1];
          if (token) return token;
        }
        return undefined;
      },
      { timeout: 60_000, message: `no tracking link emailed to ${to}` },
    )
    .toBeTruthy();
  return token!;
}

/**
 * A project and a published public portal on it taking requests without an
 * account, with one request type, through the API as the admin signed in
 * on `admin`.
 */
async function anonymousPortal(admin: Page, key: string, slug: string): Promise<void> {
  await admin.evaluate(
    async ({ key, slug }) => {
      const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
      const headers = { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken };
      const call = async (
        method: string,
        url: string,
        body: unknown,
        extra: Record<string, string> = {},
      ) => {
        const response = await fetch(url, {
          method,
          headers: { ...headers, ...extra },
          body: JSON.stringify(body),
        });
        if (!response.ok)
          throw new Error(`${method} ${url}: ${response.status} ${await response.text()}`);
        return response.json();
      };
      const project = await call('POST', '/api/v1/nodes', {
        type: 'project',
        name: `Project ${key}`,
        key,
      });
      const portal = await call('POST', '/api/v1/portals', {
        name: `Help desk ${key}`,
        slug,
        projectId: project.id,
        visibility: 'public',
        anonymousEnabled: true,
      });
      const options = (await (
        await fetch(`/api/v1/portals/${portal.id}/request-type-options`)
      ).json()) as {
        issueTypes: {
          id: string;
          offerable: boolean;
          fields: {
            builtin?: string | null;
            fieldId?: string | null;
            requiredByConfiguration: boolean;
          }[];
        }[];
      };
      const issueType = options.issueTypes.find((t) => t.offerable)!;
      const fields = [
        { builtin: 'summary', required: true },
        { builtin: 'description', required: false },
        ...issueType.fields
          .filter((f) => f.fieldId && f.requiredByConfiguration)
          .map((f) => ({ fieldId: f.fieldId, required: true })),
      ];
      await call('POST', `/api/v1/portals/${portal.id}/request-types`, {
        nameTranslations: { en: 'Ask a question', fr: 'Poser une question' },
        icon: 'help',
        issueTypeId: issueType.id,
        fields,
      });
      await call(
        'PUT',
        `/api/v1/portals/${portal.id}/publication`,
        { published: true },
        { 'if-match': '*' },
      );
    },
    { key, slug },
  );
}

test('a visitor sends a request without an account and follows it through the emailed link', async ({
  browser,
  playwright,
}) => {
  test.setTimeout(240_000);
  const run = Date.now().toString(36).toUpperCase().slice(-6);
  const key = `AN${run}`;
  const slug = `help-${run.toLowerCase()}`;
  const email = `e2e-visitor-${run.toLowerCase()}@example.test`;
  const catcher = await playwright.request.newContext({ baseURL: mailpit });

  const admin = await newPage(browser);
  await admin.goto('/sign-in');
  await admin.getByLabel('Email').fill(adminEmail!);
  await admin.getByLabel('Password').fill(adminSecret!);
  await admin.getByRole('button', { name: 'Sign in' }).click();
  await expect(admin.getByRole('heading', { level: 1 })).toHaveText('Home');
  await anonymousPortal(admin, key, slug);

  // A visitor without an account sends a request with their email.
  const visitor = await newPage(browser);
  await visitor.goto(`/portal/${slug}`);
  await expect(visitor.getByRole('heading', { level: 1 })).toHaveText(`Help desk ${key}`);
  await visitor.getByRole('link', { name: /Ask a question/ }).click();
  await expect(visitor.getByRole('heading', { level: 1 })).toContainText('Ask a question');
  await expect(visitor.locator('input[type="file"]')).toHaveCount(0);
  await visitor.getByRole('textbox', { name: 'Your email address' }).fill(email);
  await visitor.getByRole('textbox', { name: 'Summary' }).fill('How do I reset my badge?');
  await visitor.getByRole('textbox', { name: 'Description' }).click();
  await visitor.keyboard.type('It stopped opening the doors.');
  await accessibleAtBothWidths(visitor, 'request form without an account');
  await visitor.getByRole('button', { name: 'Send the request' }).click();
  const received = visitor.getByRole('heading', {
    name: new RegExp(`^Request ${key}-\\d+ received$`),
  });
  await expect(received).toBeVisible({ timeout: 30_000 });
  await expect(visitor.locator('main')).toContainText(`A link to follow it was sent to ${email}.`);
  const ticket = /(\w+-\d+)/.exec((await received.textContent())!)![1];
  await accessibleAtBothWidths(visitor, 'request received');

  // The team sees who sent it, and answers publicly.
  await admin.goto(`/issues/${ticket}`);
  await expect(admin.getByRole('heading', { level: 1 })).toContainText('How do I reset my badge?');
  await expect(admin.locator('.detail', { hasText: 'Reporter' })).toContainText(
    `${email} (no account)`,
  );
  await admin.getByRole('tab', { name: /^Comments \(\d+\)$/ }).click();
  const comments = admin.locator('app-issue-comments');
  await comments.getByRole('textbox', { name: 'Add a comment' }).click();
  await admin.keyboard.type('Bring it to the front desk.');
  await comments.locator('mat-button-toggle', { hasText: /^Public/ }).click();
  await comments.getByRole('button', { name: 'Comment', exact: true }).click();
  await expect(comments.locator('.comment')).toHaveCount(1);

  // Through the emailed link, the requester reads the answer and replies.
  const token = await trackingToken(catcher, email);
  await visitor.goto(`/portal/${slug}/track?token=${token}`);
  await expect(visitor.getByRole('heading', { level: 1 })).toHaveText('How do I reset my badge?');
  await expect(visitor.locator('main')).toContainText(`You follow this request as ${email}.`);
  const thread = visitor.locator('main .comments');
  await expect(thread.locator('.comment')).toHaveCount(1);
  await expect(thread).toContainText('Bring it to the front desk.');
  await visitor.getByRole('textbox', { name: 'Your reply' }).click();
  await visitor.keyboard.type('Thanks, on my way.');
  await visitor.getByRole('button', { name: 'Send', exact: true }).click();
  await expect(thread.locator('.comment')).toHaveCount(2);
  await expect(thread.locator('.comment.mine')).toContainText('Thanks, on my way.');
  await accessibleAtBothWidths(visitor, 'tracking page');

  // The team reads the reply, signed with the requester's email.
  await admin.reload();
  await admin.getByRole('tab', { name: /^Comments \(\d+\)$/ }).click();
  await expect(admin.locator('app-issue-comments .comment')).toHaveCount(2);
  await expect(admin.locator('app-issue-comments .comment').last()).toContainText(
    `${email} (no account)`,
  );

  // A tampered link opens nothing.
  const tampered = token.slice(0, -1) + (token.endsWith('A') ? 'B' : 'A');
  await visitor.goto(`/portal/${slug}/track?token=${tampered}`);
  await expect(visitor.getByRole('heading', { level: 1 })).toHaveText('Invalid tracking link');
  await expect(visitor.locator('main')).not.toContainText('How do I reset my badge?');

  await catcher.dispose();
  await visitor.context().close();
  await admin.context().close();
});
