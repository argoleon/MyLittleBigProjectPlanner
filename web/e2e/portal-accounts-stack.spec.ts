/**
 * External accounts of a portal, on the production stack, nothing mocked
 * (L13-US04): the tenant admin invites an email to an invitation-only
 * portal from its settings; the worker emails the link (read back from
 * Mailpit); the invitee chooses a name and a password and lands on the
 * portal, signed in. Signed out, they sign in again with the password,
 * then with a link emailed to them. Their account opens nothing of the
 * internal application. The admin revokes the invitation: the portal no
 * longer lets them in. The portal pages are checked with axe.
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

/** The token of the last email to `to` holding a link matching `link` (its token captured). */
async function emailedToken(catcher: APIRequestContext, to: string, link: RegExp, seen: ReadonlySet<string> = new Set()): Promise<string> {
  let token: string | undefined;
  await expect
    .poll(
      async () => {
        const search = await (await catcher.get('/api/v1/search', { params: { query: `to:"${to}"` } })).json();
        for (const { ID: id } of (search.messages ?? []) as { ID: string }[]) {
          const message = await (await catcher.get(`/api/v1/message/${id}`)).json();
          const found = link.exec(message.Text as string)?.[1];
          if (found && !seen.has(found)) {
            token = found;
            return token;
          }
        }
        return undefined;
      },
      { timeout: 60_000, message: `no email to ${to} with ${link}` },
    )
    .toBeTruthy();
  return token!;
}

/** A published, invitation-only portal, through the API as the admin signed in on `admin`; returns its id. */
async function invitationOnlyPortal(admin: Page, key: string, slug: string): Promise<string> {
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
      const portal = await call('POST', '/api/v1/portals', { name: `Suppliers ${key}`, slug, projectId: project.id, visibility: 'invitation_only' });
      await call('PUT', `/api/v1/portals/${portal.id}/publication`, { published: true }, { 'if-match': '*' });
      return portal.id as string;
    },
    { key, slug },
  );
}

test('an invited external account joins a portal, signs in with a password or a link, and loses access once revoked', async ({ browser, playwright }) => {
  test.setTimeout(240_000);
  const run = Date.now().toString(36).toUpperCase().slice(-6);
  const key = `PA${run}`;
  const slug = `suppliers-${run.toLowerCase()}`;
  const invitee = `e2e-supplier-${run.toLowerCase()}@example.test`;
  const secret = `supplier passphrase ${run}`;
  const catcher = await playwright.request.newContext({ baseURL: mailpit });

  // The admin invites from the portal's settings.
  const admin = await newPage(browser);
  await admin.goto('/sign-in');
  await admin.getByLabel('Email').fill(adminEmail!);
  await admin.getByLabel('Password').fill(adminSecret!);
  await admin.getByRole('button', { name: 'Sign in' }).click();
  await expect(admin.getByRole('heading', { level: 1 })).toHaveText('Home');
  const portalId = await invitationOnlyPortal(admin, key, slug);
  await admin.goto(`/portals/${portalId}/invitations`);
  await expect(admin.getByRole('heading', { name: 'No invitation yet' })).toBeVisible();
  await admin.getByRole('button', { name: 'Invite' }).click();
  await admin.getByRole('dialog').getByLabel('Email').fill(invitee);
  await admin.getByRole('dialog').getByRole('button', { name: 'Send the invitation' }).click();
  await expect(admin.getByRole('status')).toHaveText(`Invitation sent to ${invitee}.`);
  await expect(admin.getByRole('row').filter({ hasText: invitee })).toContainText('Pending');
  expect(await accessibilityViolations(admin), 'invitations tab').toEqual([]);

  // The invitee accepts, chooses a name and a password, and lands on the portal.
  const invitationToken = await emailedToken(catcher, invitee, /\/accept-invitation\?token=([A-Za-z0-9_-]+)/);
  const page = await newPage(browser);
  await page.goto(`/portal/${slug}/accept-invitation?token=${invitationToken}`);
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Join the portal');
  await expect(page.getByText(`invites you to the Suppliers ${key} portal`)).toBeVisible();
  expect(await accessibilityViolations(page), 'invitation page').toEqual([]);
  await page.getByLabel('Your name').fill('E2E Supplier');
  await page.getByLabel('Choose a password').fill(secret);
  await page.getByLabel('Confirm the password').fill(secret);
  await page.getByRole('button', { name: 'Accept the invitation' }).click();
  await expect(page).toHaveURL(new RegExp(`/portal/${slug}$`));
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(`Suppliers ${key}`);
  await expect(page.getByRole('button', { name: 'Account: E2E Supplier' })).toBeVisible();

  // An external account opens nothing of the internal application.
  expect(await page.evaluate(async () => (await fetch('/api/v1/me')).status)).toBe(403);

  // Signed out, they sign in again with the password, back on the page they asked for.
  await page.getByRole('button', { name: 'Account: E2E Supplier' }).click();
  await page.getByRole('menuitem', { name: 'Sign out' }).click();
  await expect(page.getByRole('heading', { name: 'Sign in to open this portal.' })).toBeVisible();
  await page.locator('main').getByRole('link', { name: 'Sign in' }).click();
  await expect(page).toHaveURL(new RegExp(`/portal/${slug}/sign-in\\?returnUrl=`));
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(`Sign in to Suppliers ${key}`);
  expect(await accessibilityViolations(page), 'portal sign-in page').toEqual([]);
  await page.getByLabel('Email').fill(invitee);
  await page.getByLabel('Password').fill(secret);
  await page.getByRole('button', { name: 'Sign in', exact: true }).click();
  await expect(page).toHaveURL(new RegExp(`/portal/${slug}$`));
  await expect(page.getByRole('button', { name: 'Account: E2E Supplier' })).toBeVisible();

  // Then with a link emailed to them.
  await page.getByRole('button', { name: 'Account: E2E Supplier' }).click();
  await page.getByRole('menuitem', { name: 'Sign out' }).click();
  await expect(page.getByRole('heading', { name: 'Sign in to open this portal.' })).toBeVisible();
  await page.locator('main').getByRole('link', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(`Sign in to Suppliers ${key}`);
  await page.getByLabel('Email').fill(invitee);
  await page.getByRole('button', { name: 'Email me a sign-in link' }).click();
  await expect(page.getByRole('status')).toContainText('a sign-in link is on its way');
  const linkToken = await emailedToken(catcher, invitee, /\/magic-link\?token=([A-Za-z0-9_-]+)/);
  await page.goto(`/portal/${slug}/magic-link?token=${linkToken}`);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page).toHaveURL(new RegExp(`/portal/${slug}$`));
  await expect(page.getByRole('button', { name: 'Account: E2E Supplier' })).toBeVisible();

  // The admin revokes the invitation: the portal no longer lets them in.
  await admin.reload();
  const row = admin.getByRole('row').filter({ hasText: invitee });
  await expect(row).toContainText('Accepted by E2E Supplier');
  await row.getByRole('button', { name: `Actions for ${invitee}` }).click();
  await admin.getByRole('menuitem', { name: 'Revoke' }).click();
  await admin.getByRole('dialog').getByRole('button', { name: 'Revoke' }).click();
  await expect(admin.getByRole('status')).toHaveText(`Invitation of ${invitee} revoked.`);
  await page.reload();
  await expect(page.getByRole('heading', { name: 'Your account does not give access to this portal.' })).toBeVisible();

  await catcher.dispose();
  await page.context().close();
  await admin.context().close();
});
