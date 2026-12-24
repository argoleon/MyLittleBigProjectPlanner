/**
 * Personal API tokens on the production stack, nothing mocked.
 *
 * - L15-US01: a member creates a token with the scope `tickets:read` in My
 *   account, sees its value once, reads a ticket with it, is refused a
 *   creation for want of the scope, sees its last use, then revokes it: the
 *   token is refused from the next call.
 * - L15-US02: a token never reaches more than its owner sees (a project
 *   without a role answers 404, a role without `create_ticket` 403), nor
 *   more than its scopes (`insufficient_scope`); the documentation names
 *   each operation's scope, `admin` is not offered to a member, and the
 *   session of the web interface is not narrowed by any scope.
 *
 * Each test invites a member of its own, so that no other spec sees its
 * roles or tokens, and grants roles on its own projects only.
 *
 * Runs with `just compose-e2e` only: deploy/tests/e2e.sh creates the admin
 * and passes E2E_ADMIN_EMAIL, E2E_ADMIN_SECRET and E2E_MAILPIT_URL.
 */
import { randomUUID } from 'node:crypto';

import {
  type APIRequestContext,
  type APIResponse,
  type Browser,
  type Page,
  type PlaywrightWorkerArgs,
  expect,
  test,
} from '@playwright/test';

import { accessibilityViolations } from './fixtures';

const adminEmail = process.env['E2E_ADMIN_EMAIL'];
const adminSecret = process.env['E2E_ADMIN_SECRET'];
const mailpit = process.env['E2E_MAILPIT_URL'];

test.skip(!adminEmail || !adminSecret || !mailpit, 'needs the compose stack (just compose-e2e)');

type Playwright = PlaywrightWorkerArgs['playwright'];

/** A project to seed, with one story, and the role its member gets on it. */
interface Project {
  key: string;
  name: string;
  role?: 'Contributor' | 'Reader';
}

/** A token of `GET /api/v1/me/api-tokens`, as far as the tests read it. */
interface ListedToken {
  name: string;
  tenantName: string;
  expiresOn: string;
  lastUsedAt: string | null;
}

async function signIn(page: Page, email: string, secret: string): Promise<void> {
  await page.goto('/sign-in');
  await page.getByLabel('Email').fill(email);
  await page.getByLabel('Password').fill(secret);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Home');
}

/**
 * A call of the web front end, as the account signed in on `page`, with its
 * CSRF token: the JSON answered, an error above 299.
 */
async function call<T>(page: Page, path: string, method = 'GET', body?: object): Promise<T> {
  return page.evaluate(
    async ({ path, method, body }) => {
      const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
      const response = await fetch(path, {
        method,
        headers: {
          'content-type': 'application/json',
          'x-csrf-token': session.csrfToken,
          'idempotency-key': crypto.randomUUID(),
        },
        body: body ? JSON.stringify(body) : undefined,
      });
      const text = await response.text();
      if (response.status >= 300) throw new Error(`${method} ${path}: ${response.status} ${text}`);
      return (text ? JSON.parse(text) : null) as T;
    },
    { path, method, body },
  );
}

/**
 * As the admin signed in on `admin`: `projects` with one story each, and an
 * invitation of `email` as a member of the organization. By key, the id
 * of each project and of its story type.
 */
async function seed(
  admin: Page,
  projects: Project[],
  email: string,
): Promise<Map<string, { node: string; story: string }>> {
  const ids = new Map<string, { node: string; story: string }>();
  for (const project of projects) {
    const node = await call<{ id: string }>(admin, '/api/v1/nodes', 'POST', {
      type: 'project',
      name: project.name,
      key: project.key,
    });
    const form = await call<{ types: { id: string; key: string }[] }>(
      admin,
      `/api/v1/projects/${project.key}/issue-form`,
    );
    const story = form.types.find((type) => type.key === 'story')!.id;
    ids.set(project.key, { node: node.id, story });
    await call(admin, `/api/v1/projects/${project.key}/issues`, 'POST', {
      summary: `Home page of ${project.name}`,
      typeId: story,
      priority: 'medium',
    });
  }
  await call(admin, '/api/v1/tenant/invitations', 'POST', {
    email,
    accountType: 'internal',
    tenantRole: 'member',
  });
  return ids;
}

/** The member `email` joins from the invitation the worker emailed, in a browser of their own. */
async function join(
  browser: Browser,
  playwright: Playwright,
  email: string,
  secret: string,
): Promise<Page> {
  const catcher = await playwright.request.newContext({ baseURL: mailpit });
  let token: string | undefined;
  await expect
    .poll(
      async () => {
        const search = await (
          await catcher.get('/api/v1/search', { params: { query: `to:"${email}"` } })
        ).json();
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
  const context = await browser.newContext();
  await context.addInitScript(() => localStorage.setItem('mlbpp.language', 'en'));
  const page = await context.newPage();
  await page.goto(`/accept-invitation?token=${token}`);
  await page.getByLabel('Your name').fill('E2E Token Owner');
  await page.getByLabel('Choose a password').fill(secret);
  await page.getByLabel('Confirm the new password').fill(secret);
  await page.getByRole('button', { name: 'Join' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Home');
  return page;
}

/** As the admin: the role `role` on the project `node` to the member `email`. */
async function grant(admin: Page, node: string, email: string, role: string): Promise<void> {
  const candidates = await call<{ kind: string; id: string; email: string | null }[]>(
    admin,
    `/api/v1/nodes/${node}/grant-candidates?search=${encodeURIComponent(email)}`,
  );
  const member = candidates.find(
    (candidate) => candidate.kind === 'member' && candidate.email === email,
  );
  const roles = await call<{ id: string; labelTranslations: Record<string, string> }[]>(
    admin,
    `/api/v1/nodes/${node}/grantable-roles`,
  );
  const roleId = roles.find((candidate) => candidate.labelTranslations['en'] === role)?.id;
  expect(member, `grant candidate ${email}`).toBeDefined();
  expect(roleId, `role ${role}`).toBeDefined();
  await call(admin, `/api/v1/nodes/${node}/grants`, 'POST', { roleId, accountId: member!.id });
}

/**
 * A script calling the API with the token `value`, from Node, without the
 * browser or its session. Node's requests ignore E2E_HOST_RULES (Chromium
 * only): they go to the host it maps the stack's to (Traefik), with the
 * stack's own host name in `Host`, which also gives TLS its server name.
 */
async function script(
  playwright: Playwright,
  baseURL: string,
  value: string,
): Promise<APIRequestContext> {
  const url = new URL(baseURL);
  const rule = /^MAP (\S+) (\S+)$/.exec(process.env['E2E_HOST_RULES'] ?? '');
  const target = new URL(baseURL);
  if (rule && rule[1] === url.hostname) target.hostname = rule[2];
  return playwright.request.newContext({
    baseURL: target.origin,
    ignoreHTTPSErrors: true,
    extraHTTPHeaders: { host: url.host, authorization: `Bearer ${value}` },
  });
}

/** The checkbox of `scope`, its code followed by its description. */
function scopeName(scope: string): RegExp {
  return new RegExp(`^${scope}(?![a-z:])`);
}

/** The Problem Details of a refusal: its status and stable code. */
async function refusal(response: APIResponse): Promise<{ status: number; code: string }> {
  expect(response.headers()['content-type']).toContain('application/problem+json');
  return { status: response.status(), code: ((await response.json()) as { code: string }).code };
}

/**
 * In My account, through the account menu: creates the token `name` with
 * the only scope `scope`, at the proposed expiry; its value, shown once.
 */
async function createToken(page: Page, name: string, scope: string): Promise<string> {
  await page.getByRole('button', { name: /^Account: / }).click();
  await page.getByRole('menuitem', { name: 'My account' }).click();
  await expect(page).toHaveURL(/\/account$/);
  const card = page.locator('app-api-tokens-card');
  await card.getByRole('button', { name: 'Create a token' }).click();
  const dialog = page.getByRole('dialog', { name: 'Create an API token' });
  await dialog.getByLabel('Name').fill(name);
  await dialog.getByRole('checkbox', { name: scopeName(scope) }).check();
  // The proposed last day, kept.
  await expect(dialog.getByLabel('Last day it works')).not.toHaveValue('');
  await dialog.getByRole('button', { name: 'Create the token' }).click();

  const created = page.getByRole('dialog', { name: 'Token created' });
  await expect(created.getByRole('status')).toContainText(
    'Copy it now: it will never be shown again.',
  );
  const field = created.getByRole('textbox', { name: `Token “${name}”` });
  await expect(field).toHaveValue(/^mlbpp_pat_/);
  const value = await field.inputValue();
  await created.getByRole('button', { name: 'I copied the token' }).click();
  await expect(created).toHaveCount(0);
  return value;
}

test('a personal API token reads a ticket within its scope, then is refused once revoked', async ({
  page,
  browser,
  playwright,
  baseURL,
}) => {
  test.setTimeout(180_000);
  const stamp = Date.now();
  const key = `TK${String(stamp).slice(-6)}`;
  const email = `e2e-token-${stamp}@example.test`;
  const secret = `token passphrase ${stamp}`;
  const name = 'Acceptance script';

  // The project, its ticket, and a member who may create tickets in it.
  await page.context().addInitScript(() => localStorage.setItem('mlbpp.language', 'en'));
  await signIn(page, adminEmail!, adminSecret!);
  const ids = await seed(page, [{ key, name: `Website ${key}` }], email);
  const member = await join(browser, playwright, email, secret);
  await grant(page, ids.get(key)!.node, email, 'Contributor');

  // Created in My account: its value shown once, then nowhere.
  const value = await createToken(member, name, 'tickets:read');
  const card = member.locator('app-api-tokens-card');
  const row = card.locator('tr.mat-mdc-row', {
    has: member.getByRole('rowheader', { name, exact: true }),
  });
  await expect(row).toHaveCount(1);
  await expect(member.locator('input.value')).toHaveCount(0);
  expect(await member.content()).not.toContain(value);

  // A script reads the ticket with it.
  const api = await script(playwright, baseURL!, value);
  const read = await api.get(`/api/v1/issues/${key}-1`);
  expect(read.status()).toBe(200);
  expect(((await read.json()) as { key: string }).key).toBe(`${key}-1`);

  // A creation needs `tickets:write`: refused, nothing created.
  const create = await api.post(`/api/v1/projects/${key}/issues`, {
    headers: { 'idempotency-key': randomUUID() },
    data: { summary: 'Scope check' },
  });
  expect(await refusal(create)).toEqual({ status: 403, code: 'insufficient_scope' });
  expect((await api.get(`/api/v1/issues/${key}-2`)).status()).toBe(404);

  // Its row: the organization, the scope, the expiry and the last use, today.
  // The use is recorded in the background: wait for it, then reload.
  let token: ListedToken | undefined;
  await expect
    .poll(
      async () => {
        token = (await call<ListedToken[]>(member, '/api/v1/me/api-tokens')).find(
          (candidate) => candidate.name === name,
        );
        return token?.lastUsedAt ?? null;
      },
      { message: 'the use of the token was never recorded' },
    )
    .not.toBeNull();
  expect(Date.now() - Date.parse(token!.lastUsedAt!)).toBeLessThan(10 * 60_000);
  await member.reload();
  const cells = row.getByRole('cell');
  await expect(cells.nth(0)).toHaveText(token!.tenantName);
  await expect(cells.nth(1)).toHaveText('tickets:read');
  const [year, month, day] = token!.expiresOn.split('-').map(Number);
  const expiry = new Intl.DateTimeFormat('en-US', { dateStyle: 'medium', timeZone: 'UTC' }).format(
    Date.UTC(year, month - 1, day),
  );
  await expect(cells.nth(2)).toHaveText(expiry);
  await expect(cells.nth(3)).not.toHaveText('Never');
  expect(await accessibilityViolations(member), 'My account with a token').toEqual([]);

  // Revoked after confirmation: refused from the next call.
  await row
    .getByRole('button', { name: `Revoke the token ${name} (${token!.tenantName})` })
    .click();
  await member.getByRole('dialog').getByRole('button', { name: 'Revoke' }).click();
  await expect(card.getByRole('status')).toHaveText('The token is revoked.');
  expect(await refusal(await api.get(`/api/v1/issues/${key}-1`))).toEqual({
    status: 401,
    code: 'token.invalid',
  });
  await api.dispose();
  await member.context().close();
});

test('a token needs both the scope and its owner’s permission', async ({
  page,
  browser,
  playwright,
  baseURL,
}) => {
  test.setTimeout(180_000);
  const stamp = Date.now();
  const suffix = String(stamp).slice(-6);
  const web = `TW${suffix}`;
  const mobile = `TM${suffix}`;
  const reference = `TR${suffix}`;
  const email = `e2e-scope-${stamp}@example.test`;
  const secret = `scope passphrase ${stamp}`;

  // WEB with a role, MOB without, and a third project read only.
  await page.context().addInitScript(() => localStorage.setItem('mlbpp.language', 'en'));
  await signIn(page, adminEmail!, adminSecret!);
  const ids = await seed(
    page,
    [
      { key: web, name: `Website ${web}` },
      { key: mobile, name: `Mobile app ${mobile}` },
      { key: reference, name: `Reference ${reference}` },
    ],
    email,
  );
  const member = await join(browser, playwright, email, secret);
  await grant(page, ids.get(web)!.node, email, 'Contributor');
  await grant(page, ids.get(reference)!.node, email, 'Reader');

  // The documentation names the scope of each operation, at the end of its description.
  await member.getByRole('button', { name: 'Help', exact: true }).click();
  const opened = member.context().waitForEvent('page');
  await member.getByRole('menuitem', { name: 'API documentation (opens in a new tab)' }).click();
  const docs = await opened;
  for (const [operation, scope] of [
    ['getIssue', 'tickets:read'],
    ['listResources', 'workload:read'],
  ]) {
    const block = docs.locator('.opblock', {
      has: docs.locator('.opblock-summary-operation-id', { hasText: new RegExp(`^${operation}$`) }),
    });
    await block.locator('.opblock-summary-control').click();
    await expect(block.locator('.opblock-description-wrapper')).toContainText(
      new RegExp(`API token: scope ${scope}\\.\\s*$`),
    );
  }
  await docs.close();

  // `admin` is not offered to a member.
  const value = await createToken(member, `Scopes ${suffix}`, 'tickets:read');
  await member
    .locator('app-api-tokens-card')
    .getByRole('button', { name: 'Create a token' })
    .click();
  const dialog = member.getByRole('dialog', { name: 'Create an API token' });
  await expect(dialog.getByRole('checkbox', { name: scopeName('tickets:read') })).toBeVisible();
  await expect(dialog.getByRole('checkbox', { name: scopeName('tickets:write') })).toBeVisible();
  await expect(dialog.getByRole('checkbox', { name: scopeName('admin') })).toHaveCount(0);
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  await expect(dialog).toHaveCount(0);

  // The token reaches what its owner sees, nothing more: MOB is not found.
  const api = await script(playwright, baseURL!, value);
  expect((await api.get(`/api/v1/issues/${web}-1`)).status()).toBe(200);
  expect(await refusal(await api.get(`/api/v1/issues/${mobile}-1`))).toEqual({
    status: 404,
    code: 'not_found',
  });
  // Its owner may list the resources, its scopes may not.
  await call(member, '/api/v1/resources');
  expect(await refusal(await api.get('/api/v1/resources'))).toEqual({
    status: 403,
    code: 'insufficient_scope',
  });
  await api.dispose();

  // With the scope to create, still not beyond the owner's role: a Reader may not.
  const { today } = await call<{ today: string }>(member, '/api/v1/me/api-tokens/options');
  const writer = await call<{ value: string }>(member, '/api/v1/me/api-tokens', 'POST', {
    name: `Writer ${suffix}`,
    scopes: ['tickets:write'],
    expiresOn: today,
  });
  const writing = await script(playwright, baseURL!, writer.value);
  const denied = await writing.post(`/api/v1/projects/${reference}/issues`, {
    headers: { 'idempotency-key': randomUUID() },
    data: { summary: 'Permission check', typeId: ids.get(reference)!.story },
  });
  expect(await refusal(denied)).toEqual({ status: 403, code: 'permission.denied' });
  expect((await writing.get(`/api/v1/issues/${reference}-2`)).status()).toBe(404);
  await writing.dispose();

  // Scopes narrow tokens only: in the web interface, the status changes as usual.
  await member.goto(`/issues/${web}-1`);
  await expect(member.getByRole('button', { name: 'Status: To do. Change it' })).toBeVisible();
  await member.getByRole('button', { name: 'Start', exact: true }).click();
  await expect(
    member.getByRole('button', { name: 'Status: In progress. Change it' }),
  ).toBeVisible();
  await member.context().close();
});
