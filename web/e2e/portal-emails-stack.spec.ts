/**
 * Emails to requesters, on the production stack, nothing mocked (L13-US06):
 * the admin writes the portal's own acknowledgment in the Emails tab and
 * previews it; a visitor sends a request without an account and receives
 * that acknowledgment (read back from Mailpit); an internal note of the
 * team sends nothing, a public answer sends the default "new reply" email,
 * whose own tracking link opens the request. The Emails tab is checked
 * with axe.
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

interface Caught {
  readonly subject: string;
  readonly text: string;
}

/** The emails Mailpit caught for `to`, newest first. */
async function caught(catcher: APIRequestContext, to: string): Promise<Caught[]> {
  const search = await (await catcher.get('/api/v1/search', { params: { query: `to:"${to}"` } })).json();
  const emails: Caught[] = [];
  for (const { ID: id } of (search.messages ?? []) as { ID: string }[]) {
    const message = await (await catcher.get(`/api/v1/message/${id}`)).json();
    emails.push({ subject: message.Subject as string, text: message.Text as string });
  }
  return emails;
}

/** The email to `to` whose subject is `subject`, once it arrives. */
async function emailTo(catcher: APIRequestContext, to: string, subject: string): Promise<Caught> {
  let found: Caught | undefined;
  await expect
    .poll(
      async () => {
        found = (await caught(catcher, to)).find((e) => e.subject === subject);
        return found?.subject;
      },
      { timeout: 60_000, message: `no email "${subject}" to ${to}` },
    )
    .toBe(subject);
  return found!;
}

function tokenIn(email: Caught): string {
  const token = /\/track\?token=([A-Za-z0-9_-]+)/.exec(email.text)?.[1];
  expect(token, email.text).toBeTruthy();
  return token!;
}

/**
 * A project and a published public portal on it taking requests without an
 * account, with one request type, through the API as the admin signed in
 * on `admin`: the portal's id.
 */
async function anonymousPortal(admin: Page, key: string, slug: string): Promise<string> {
  return admin.evaluate(
    async ({ key, slug }) => {
      const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
      const headers = { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken };
      const call = async (method: string, url: string, body: unknown, extra: Record<string, string> = {}) => {
        const response = await fetch(url, { method, headers: { ...headers, ...extra }, body: JSON.stringify(body) });
        if (!response.ok) throw new Error(`${method} ${url}: ${response.status} ${await response.text()}`);
        return response.json();
      };
      const project = await call('POST', '/api/v1/nodes', { type: 'project', name: `Project ${key}`, key });
      const portal = await call('POST', '/api/v1/portals', {
        name: `Help desk ${key}`,
        slug,
        projectId: project.id,
        visibility: 'public',
        anonymousEnabled: true,
      });
      const options = (await (await fetch(`/api/v1/portals/${portal.id}/request-type-options`)).json()) as {
        issueTypes: {
          id: string;
          offerable: boolean;
          fields: { builtin?: string | null; fieldId?: string | null; requiredByConfiguration: boolean }[];
        }[];
      };
      const issueType = options.issueTypes.find((t) => t.offerable)!;
      const fields = [
        { builtin: 'summary', required: true },
        ...issueType.fields.filter((f) => f.fieldId && f.requiredByConfiguration).map((f) => ({ fieldId: f.fieldId, required: true })),
      ];
      await call('POST', `/api/v1/portals/${portal.id}/request-types`, {
        nameTranslations: { en: 'Ask a question', fr: 'Poser une question' },
        icon: 'help',
        issueTypeId: issueType.id,
        fields,
      });
      await call('PUT', `/api/v1/portals/${portal.id}/publication`, { published: true }, { 'if-match': '*' });
      return portal.id as string;
    },
    { key, slug },
  );
}

test('requesters receive the portal’s emails: its own acknowledgment, then public answers only', async ({ browser, playwright }) => {
  test.setTimeout(240_000);
  const run = Date.now().toString(36).toUpperCase().slice(-6);
  const key = `EM${run}`;
  const slug = `mails-${run.toLowerCase()}`;
  const email = `e2e-requester-${run.toLowerCase()}@example.test`;
  const catcher = await playwright.request.newContext({ baseURL: mailpit });

  const admin = await newPage(browser);
  await admin.goto('/sign-in');
  await admin.getByLabel('Email').fill(adminEmail!);
  await admin.getByLabel('Password').fill(adminSecret!);
  await admin.getByRole('button', { name: 'Sign in' }).click();
  await expect(admin.getByRole('heading', { level: 1 })).toHaveText('Home');
  const portal = await anonymousPortal(admin, key, slug);

  // The admin writes the portal's own acknowledgment and previews it.
  await admin.goto(`/portals/${portal}/emails`);
  const received = admin.locator('mat-expansion-panel[data-notice="received"]');
  await expect(received.locator('.state')).toHaveText('Default');
  await received.locator('mat-expansion-panel-header').click();
  await received.locator('[data-field="subject-en"]').fill('Thanks for {{key}}');
  await received.locator('[data-field="body-en"]').fill('Hello,\n\nWe have your request {{key}} about “{{summary}}”.');
  // A single-choice toggle group: its toggles are radios.
  await received.getByRole('radio', { name: 'EN', exact: true }).click();
  await received.getByRole('button', { name: 'Preview' }).click();
  await expect(received.locator('.preview-subject')).toContainText('Thanks for SUP-42');
  await expect(received.locator('.preview-body')).toContainText('We have your request SUP-42 about “The printer does not print”.');
  expect(await accessibilityViolations(admin), 'Emails tab').toEqual([]);
  await received.getByRole('button', { name: 'Save' }).click();
  await expect(received.getByRole('status')).toHaveText('The template is saved: requesters receive it from now on.');
  await expect(received.locator('.state')).toHaveText('Customized');

  // A visitor sends a request without an account: the portal's acknowledgment.
  const visitor = await newPage(browser);
  await visitor.goto(`/portal/${slug}`);
  await visitor.getByRole('link', { name: /Ask a question/ }).click();
  await visitor.getByRole('textbox', { name: 'Your email address' }).fill(email);
  await visitor.getByRole('textbox', { name: 'Summary' }).fill('Projector out of order');
  await visitor.getByRole('button', { name: 'Send the request' }).click();
  const heading = visitor.getByRole('heading', { name: new RegExp(`^Request ${key}-\\d+ received$`) });
  await expect(heading).toBeVisible({ timeout: 30_000 });
  const ticket = /(\w+-\d+)/.exec((await heading.textContent())!)![1];
  const acknowledgment = await emailTo(catcher, email, `Thanks for ${ticket}`);
  expect(acknowledgment.text).toContain(`We have your request ${ticket} about “Projector out of order”.`);
  expect(acknowledgment.text).toContain('works without an account');
  const firstToken = tokenIn(acknowledgment);

  // An internal note sends nothing; a public answer sends "new reply".
  await admin.goto(`/issues/${ticket}`);
  await admin.getByRole('tab', { name: /^Comments \(\d+\)$/ }).click();
  const comments = admin.locator('app-issue-comments');
  for (const [text, visibility] of [
    ['Projector bulb, order one.', 'Internal'],
    ['A technician comes this afternoon.', 'Public'],
  ] as const) {
    await comments.getByRole('textbox', { name: 'Add a comment' }).click();
    await admin.keyboard.type(text);
    await comments.locator('mat-button-toggle', { hasText: new RegExp(`^${visibility}`) }).click();
    await comments.getByRole('button', { name: 'Comment', exact: true }).click();
    await expect(comments.locator('.comment', { hasText: text })).toHaveCount(1);
  }
  const reply = await emailTo(catcher, email, `New reply on ${ticket} · Help desk ${key}`);
  expect(reply.text).toContain('A technician comes this afternoon.');
  expect(reply.text).not.toContain('Projector bulb');
  expect((await caught(catcher, email)).map((e) => e.subject).sort()).toEqual(
    [`New reply on ${ticket} · Help desk ${key}`, `Thanks for ${ticket}`].sort(),
  );

  // Each email carries its own link; both open the request.
  const replyToken = tokenIn(reply);
  expect(replyToken).not.toBe(firstToken);
  for (const token of [replyToken, firstToken]) {
    await visitor.goto(`/portal/${slug}/track?token=${token}`);
    await expect(visitor.getByRole('heading', { level: 1 })).toHaveText('Projector out of order');
    await expect(visitor.locator('main .comments')).toContainText('A technician comes this afternoon.');
  }

  await catcher.dispose();
  await visitor.context().close();
  await admin.context().close();
});
