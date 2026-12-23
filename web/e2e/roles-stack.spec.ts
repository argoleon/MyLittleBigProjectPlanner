/**
 * A node role of the organization's own on the production stack, nothing
 * mocked (L02-US07, granted on a node as in L03-US03): the tenant admin
 * creates "Delivery lead" with eight permissions in Administration › Roles,
 * named in French and in English, and grants it to a member on a project.
 * The role then counts its grant and cannot be deleted. The member comments
 * a ticket and changes its status, but is not offered, and is refused by
 * the API, what the role lacks. The admin removes Comment from the role:
 * from their next page, the member no longer has the comment field, and
 * the API refuses their comments with a stable 403.
 *
 * The member is invited by the test: a member of its own, without any role,
 * that no other spec sees. The role, named per run, is deleted at the end.
 *
 * Runs with `just compose-e2e` only: deploy/tests/e2e.sh creates the admin
 * and passes E2E_ADMIN_EMAIL, E2E_ADMIN_SECRET and E2E_MAILPIT_URL.
 */
import { type Browser, type BrowserContext, type Page, type PlaywrightTestArgs, expect, test } from '@playwright/test';

import { accessibilityViolations } from './fixtures';

const adminEmail = process.env['E2E_ADMIN_EMAIL'];
const adminSecret = process.env['E2E_ADMIN_SECRET'];
const mailpit = process.env['E2E_MAILPIT_URL'];

test.skip(!adminEmail || !adminSecret || !mailpit, 'needs the compose stack (just compose-e2e)');

/** The permissions of "Delivery lead", as the role editor names them. */
const PERMISSIONS = [
  'View',
  'Create a ticket',
  'Edit',
  'Comment',
  'Log time',
  'Assign resources',
  'Force an overload',
  'Manage sprints',
];

/** A browser of its own, in `language` on this device. */
async function newPage(browser: Browser, language: 'en' | 'fr' = 'en'): Promise<Page> {
  const context = await browser.newContext();
  await context.addInitScript((value) => localStorage.setItem('mlbpp.language', value), language);
  return context.newPage();
}

async function signIn(page: Page, email: string, secret: string): Promise<void> {
  await page.goto('/sign-in');
  await page.getByLabel('Email').fill(email);
  await page.getByLabel('Password').fill(secret);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Home');
}

/**
 * A call to the API from `page`, signed in, with its CSRF token: the status
 * and the body (JSON, or null).
 */
async function call(page: Page, method: string, path: string, body?: object, headers: Record<string, string> = {}) {
  return page.evaluate(
    async ({ method, path, body, headers }) => {
      const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
      const response = await fetch(path, {
        method,
        headers: { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken, ...headers },
        body: body ? JSON.stringify(body) : undefined,
      });
      const text = await response.text();
      return { status: response.status, body: text ? (JSON.parse(text) as Record<string, unknown>) : null };
    },
    { method, path, body, headers },
  );
}

/** Through the API, as the admin on `page`: the project `key` and its story `key`-1; the project's id. */
async function seed(page: Page, name: string, key: string): Promise<string> {
  const node = await call(page, 'POST', '/api/v1/nodes', { type: 'project', name, key });
  expect(node.status, JSON.stringify(node.body)).toBe(201);
  const form = await call(page, 'GET', `/api/v1/projects/${key}/issue-form`);
  const types = (form.body as unknown as { types: { id: string; key: string }[] }).types;
  const story = types.find((type) => type.key === 'story');
  const issue = await call(
    page,
    'POST',
    `/api/v1/projects/${key}/issues`,
    { summary: `Release notes ${key}`, typeId: story?.id, priority: 'medium' },
    { 'idempotency-key': crypto.randomUUID() },
  );
  expect(issue.status, JSON.stringify(issue.body)).toBe(201);
  return (node.body as { id: string }).id;
}

/**
 * The admin on `admin` invites `email`, who joins as `name` from the emailed
 * link in a browser of their own, in English.
 */
async function invite(
  admin: Page,
  browser: Browser,
  playwright: PlaywrightTestArgs['playwright'],
  email: string,
  name: string,
  secret: string,
): Promise<Page> {
  const invitation = await call(
    admin,
    'POST',
    '/api/v1/tenant/invitations',
    { email, accountType: 'internal', tenantRole: 'member' },
    { 'idempotency-key': crypto.randomUUID() },
  );
  expect(invitation.status, JSON.stringify(invitation.body)).toBe(201);
  const catcher = await playwright.request.newContext({ baseURL: mailpit });
  let token: string | undefined;
  await expect
    .poll(
      async () => {
        const search = await (await catcher.get('/api/v1/search', { params: { query: `to:"${email}"` } })).json();
        const id = search.messages?.[0]?.ID as string | undefined;
        if (!id) return undefined;
        const message = await (await catcher.get(`/api/v1/message/${id}`)).json();
        token = /\/accept-invitation\?token=([A-Za-z0-9_-]+)/.exec(message.Text as string)?.[1];
        return token;
      },
      { timeout: 60_000, message: 'the invitation email never arrived' },
    )
    .toBeTruthy();
  await catcher.dispose();
  const page = await newPage(browser);
  await page.goto(`/accept-invitation?token=${token}`);
  await page.getByLabel('Your name').fill(name);
  await page.getByLabel('Choose a password').fill(secret);
  await page.getByLabel('Confirm the new password').fill(secret);
  await page.getByRole('button', { name: 'Join' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Home');
  return page;
}

/**
 * Whatever a failed run left, through the API as the admin: the grants of
 * the role on the project, the role, and the member.
 */
async function cleanUp(admin: Page, roleLabel: string, projectId?: string, memberEmail?: string): Promise<void> {
  const roles = await call(admin, 'GET', '/api/v1/tenant/roles?limit=200');
  const items = (roles.body as unknown as { items: { id: string; labelTranslations: Record<string, string> }[] }).items;
  const ids = items.filter((item) => item.labelTranslations['en'] === roleLabel).map((item) => item.id);
  if (projectId && ids.length > 0) {
    const access = await call(admin, 'GET', `/api/v1/nodes/${projectId}/access`);
    const grants = access.body as unknown as { grantId: string; direct: boolean; role: { id: string } }[];
    for (const grant of grants.filter((entry) => entry.direct && ids.includes(entry.role.id))) {
      expect((await call(admin, 'DELETE', `/api/v1/nodes/${projectId}/grants/${grant.grantId}`)).status).toBe(204);
    }
  }
  for (const id of ids) {
    expect((await call(admin, 'DELETE', `/api/v1/tenant/roles/${id}`, undefined, { 'if-match': '*' })).status).toBe(204);
  }
  if (memberEmail) {
    const members = await call(admin, 'GET', `/api/v1/tenant/members?search=${encodeURIComponent(memberEmail)}`);
    const found = (members.body as unknown as { items: { accountId: string; email: string }[] }).items.filter((item) => item.email === memberEmail);
    expect(found, 'the invited member').toHaveLength(1);
    for (const member of found) {
      expect((await call(admin, 'DELETE', `/api/v1/tenant/members/${member.accountId}`, undefined, { 'if-match': '*' })).status).toBe(204);
    }
  }
}

/** Run after the test, passed or failed. */
let cleanup: (() => Promise<void>) | undefined;

test.afterEach(async () => {
  await cleanup?.();
  cleanup = undefined;
});

/** The role `label` in the roles list of the administration. */
function roleOption(page: Page, label: string) {
  return page.getByRole('listbox', { name: /^(Roles of the organization|Rôles de l’organisation)$/ }).getByRole('option').filter({ hasText: label });
}

test('a node role created by the admin applies to the member it is granted to, and loses a permission at their next page', async ({
  browser,
  playwright,
}) => {
  test.setTimeout(240_000);
  // Unique per run: the stack keeps its data, and roles are the organization's.
  const run = Date.now().toString(36).toUpperCase().slice(-6);
  const [project, key] = [`Website ${run}`, `W${run}`];
  const [roleFr, roleEn] = [`Responsable de livraison ${run}`, `Delivery lead ${run}`];
  const memberName = `Noah Carter ${run}`;
  const memberEmail = `e2e-noah-${run.toLowerCase()}-${Date.now()}@example.test`;
  const memberSecret = `noah passphrase ${Date.now()}`;

  const admin = await newPage(browser);
  const contexts: BrowserContext[] = [admin.context()];
  // What the run made so far: the member, and whatever a failed run left,
  // go after the test, so that its own error is the one reported.
  const made: { projectId?: string; member?: string } = {};
  cleanup = async () => {
    if (made.projectId) await cleanUp(admin, roleEn, made.projectId, made.member);
    for (const context of contexts) await context.close();
  };
  // Prerequisites: the project and its ticket, a member without any role.
  await signIn(admin, adminEmail!, adminSecret!);
  const projectId = await seed(admin, project, key);
  made.projectId = projectId;
  const member = await invite(admin, browser, playwright, memberEmail, memberName, memberSecret);
  made.member = memberEmail;
  contexts.push(member.context());
  await member.goto(`/issues/${key}-1`);
  await expect(member.getByRole('alert')).toContainText('This item does not exist or is no longer available.');

  // 1-2. Administration › Roles: a new role with eight permissions.
  await admin.goto('/admin/roles');
  await expect(admin.getByRole('tab', { name: 'Roles' })).toHaveAttribute('aria-selected', 'true');
  await admin.getByRole('button', { name: 'New role' }).click();
  await expect(admin.getByRole('heading', { level: 2 })).toHaveText('New role');
  await admin.getByLabel('Name in French').fill(roleFr);
  await admin.getByLabel('Name in English').fill(roleEn);
  for (const permission of PERMISSIONS) {
    await admin.getByRole('switch', { name: permission, exact: true }).click();
  }
  for (const permission of ['Manage boards', 'Manage versions', 'Manage members', 'Administer the node']) {
    await expect(admin.getByRole('switch', { name: permission, exact: true })).not.toBeChecked();
  }
  expect(await accessibilityViolations(admin), 'new role').toEqual([]);
  await admin.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(admin.getByRole('status')).toHaveText(`Role ${roleEn} saved.`);
  await expect(admin.getByRole('heading', { level: 2 })).toHaveText(`Role “${roleEn}”`);
  await expect(roleOption(admin, roleEn)).toContainText('8 / 12 permissions · Grants: 0');

  // 3. In French, the role is named in French (the device's language:
  // the menu would save it for the admin's account, which other specs share).
  const french = await newPage(browser, 'fr');
  contexts.push(french.context());
  await french.goto('/sign-in');
  const signedIn = await french.evaluate(
    async ({ email, password }) =>
      (
        await fetch('/api/v1/auth/sign-in', {
          method: 'POST',
          headers: { 'content-type': 'application/json' },
          body: JSON.stringify({ email, password }),
        })
      ).status,
    { email: adminEmail!, password: adminSecret! },
  );
  expect(signedIn).toBe(200);
  await french.goto('/admin/roles');
  await expect(french.getByRole('tab', { name: 'Rôles' })).toHaveAttribute('aria-selected', 'true');
  await expect(roleOption(french, roleFr)).toContainText('8 / 12 permissions · Attributions : 0');
  await expect(roleOption(french, roleEn)).toHaveCount(0);
  await french.context().close();
  await admin.reload();
  await expect(roleOption(admin, roleEn)).toBeVisible();
  await expect(roleOption(admin, roleFr)).toHaveCount(0);

  // 4. Granted to the member on the project, from its settings.
  await admin.goto(`/nodes/${projectId}/links`);
  await expect(admin.getByRole('heading', { level: 1 })).toHaveText(`${project} · Settings`);
  await expect(admin.getByRole('tab', { name: 'Attachments and permissions' })).toHaveAttribute('aria-selected', 'true');
  const access = admin.getByRole('region', { name: 'Effective access' });
  await access.getByRole('button', { name: 'Add a role' }).click();
  const dialog = admin.getByRole('dialog', { name: `Grant a role on ${project}` });
  await dialog.getByRole('combobox', { name: 'Member or group' }).fill(memberEmail);
  await admin.getByRole('option', { name: memberEmail }).click();
  await dialog.getByRole('combobox', { name: 'Role' }).click();
  await admin.getByRole('option', { name: roleEn, exact: true }).click();
  await dialog.getByRole('button', { name: 'Grant' }).click();
  await expect(access.getByRole('status')).toHaveText(`Role ${roleEn} granted to ${memberName}.`);
  await expect(access.getByRole('listitem').filter({ hasText: memberName })).toContainText(roleEn);

  // 5. The role counts its grant, and cannot be deleted while it has one.
  await admin.goto('/admin/roles');
  await roleOption(admin, roleEn).click();
  await expect(admin.getByRole('heading', { level: 2 })).toHaveText(`Role “${roleEn}”`);
  await expect(roleOption(admin, roleEn)).toContainText('8 / 12 permissions · Grants: 1');
  await expect(admin.getByText('Grants using this role: 1. Remove them before deleting it.')).toBeVisible();
  await expect(admin.getByRole('button', { name: 'Delete', exact: true })).toBeDisabled();

  // 6. The member comments the ticket and changes its status.
  await member.goto(`/issues/${key}-1`);
  await expect(member.getByRole('heading', { level: 1 })).toHaveText(`Release notes ${key}`);
  await member.getByRole('tab', { name: 'Comments (0)' }).click();
  const comments = member.locator('app-issue-comments');
  await comments.getByRole('textbox', { name: 'Add a comment' }).click();
  await member.keyboard.type(`Release notes drafted ${run}`);
  await comments.getByRole('button', { name: 'Comment', exact: true }).click();
  await expect(comments.locator('.comment')).toHaveCount(1);
  await expect(comments.locator('.comment')).toContainText(`Release notes drafted ${run}`);
  await expect(member.getByRole('tab', { name: 'Comments (1)' })).toBeVisible();
  await expect(member.getByRole('button', { name: 'Status: To do. Change it' })).toBeVisible();
  await member.getByRole('button', { name: 'Start', exact: true }).click();
  await expect(member.getByRole('button', { name: 'Status: In progress. Change it' })).toBeVisible();
  // What the role lacks: managing who has access to the project.
  await member.goto(`/nodes/${projectId}/links`);
  await expect(member.getByRole('heading', { level: 1 })).toHaveText(`${project} · Settings`);
  await expect(member.getByRole('region', { name: 'Parents' })).toBeVisible();
  await expect(member.getByRole('region', { name: 'Effective access' })).toHaveCount(0);
  const refusedAccess = await call(member, 'GET', `/api/v1/nodes/${projectId}/access`);
  expect(refusedAccess.status).toBe(403);
  expect(refusedAccess.body).toMatchObject({ code: 'permission.denied' });

  // 7. The admin removes Comment from the role.
  await admin.getByRole('switch', { name: 'Comment', exact: true }).click();
  await expect(admin.getByText('Unsaved changes')).toBeVisible();
  await admin.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(admin.getByRole('status')).toHaveText(`Role ${roleEn} saved.`);
  await expect(roleOption(admin, roleEn)).toContainText('7 / 12 permissions · Grants: 1');

  // 8. At the member's next page, without signing in again: no comment
  // field; the API refuses with a stable 403. Editing is still theirs.
  await member.goto(`/issues/${key}-1`);
  await expect(member.getByRole('button', { name: 'Status: In progress. Change it' })).toBeVisible();
  await member.getByRole('tab', { name: 'Comments (1)' }).click();
  await expect(comments.locator('.comment')).toContainText(`Release notes drafted ${run}`);
  await expect(comments.getByRole('textbox', { name: 'Add a comment' })).toHaveCount(0);
  await expect(comments.getByRole('button', { name: 'Comment', exact: true })).toHaveCount(0);
  const refusedComment = await call(member, 'POST', `/api/v1/issues/${key}-1/comments`, {
    content: { type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'Still here?' }] }] },
  });
  expect(refusedComment.status).toBe(403);
  expect(refusedComment.body).toMatchObject({ code: 'permission.denied', detail: 'missing permission: comment' });

  // Clean up through the interface: the grant revoked, then the role deleted.
  await admin.goto(`/nodes/${projectId}/links`);
  await access.getByRole('button', { name: `Revoke the role ${roleEn} of ${memberName}` }).click();
  await expect(access.getByRole('status')).toHaveText(`Role ${roleEn} revoked from ${memberName}.`);
  await admin.goto('/admin/roles');
  await roleOption(admin, roleEn).click();
  await expect(roleOption(admin, roleEn)).toContainText('7 / 12 permissions · Grants: 0');
  await admin.getByRole('button', { name: 'Delete', exact: true }).click();
  await admin.getByRole('dialog', { name: `Delete ${roleEn}?` }).getByRole('button', { name: 'Delete', exact: true }).click();
  await expect(admin.getByRole('status')).toHaveText(`Role ${roleEn} deleted.`);
  await expect(roleOption(admin, roleEn)).toHaveCount(0);
});
