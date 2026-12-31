/**
 * Transition rules on the production stack, nothing mocked (L04-US05, run
 * through L05-US09): in a configuration of its own, used by a project of
 * its own, the tenant admin restricts Validate to the project managers,
 * makes Send to review require the remaining work, has Start assign its
 * taker and comment, shows a transition screen before Reject, and
 * publishes. A Contributor starts a story: it is assigned to them and
 * holds the comment "via the workflow"; Send to review asks for the
 * remaining work, refused while it is empty; Validate is not offered to
 * them. A project manager sees Validate and Reject, and Reject shows the
 * screen's field first.
 *
 * The Contributor is the env member E2E Notified; the project manager is
 * a member invited by the test itself (the worker emails the link, read
 * back from Mailpit): the other env members are not safe to give a role
 * while other specs run (E2E Viewer must see no node, E2E Member's
 * password is reset by auth-stack, E2E Mfa needs a code).
 *
 * Runs with `just compose-e2e` only: deploy/tests/e2e.sh creates the
 * members and passes E2E_ADMIN_*, E2E_NOTIFIED_* and E2E_MAILPIT_URL.
 */
import { type APIRequest, type Browser, type Page, expect, test } from '@playwright/test';

import { accessibilityViolations } from './fixtures';

const adminEmail = process.env['E2E_ADMIN_EMAIL'];
const adminSecret = process.env['E2E_ADMIN_SECRET'];
const contributorEmail = process.env['E2E_NOTIFIED_EMAIL'];
const contributorSecret = process.env['E2E_NOTIFIED_SECRET'];
const mailpit = process.env['E2E_MAILPIT_URL'];

test.skip(
  !adminEmail || !adminSecret || !contributorEmail || !contributorSecret || !mailpit,
  'needs the compose stack (just compose-e2e)',
);

/** A browser of their own for the member `email`, signed in, in English. */
async function signIn(browser: Browser, email: string, secret: string): Promise<Page> {
  const context = await browser.newContext();
  await context.addInitScript(() => localStorage.setItem('mlbpp.language', 'en'));
  const page = await context.newPage();
  await page.goto('/sign-in');
  await page.getByLabel('Email').fill(email);
  await page.getByLabel('Password').fill(secret);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Home');
  return page;
}

/** Through the API, as the admin signed in on `page`: invites `email` as an internal member. */
async function invite(page: Page, email: string): Promise<void> {
  await page.evaluate(async (email) => {
    const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
    const response = await fetch('/api/v1/tenant/invitations', {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken, 'idempotency-key': crypto.randomUUID() },
      body: JSON.stringify({ email, accountType: 'internal', tenantRole: 'member' }),
    });
    if (response.status !== 201) throw new Error(`invitation: ${response.status} ${await response.text()}`);
  }, email);
}

/** The invitee joins from the link the worker emailed: their browser, signed in, in English. */
async function join(browser: Browser, request: APIRequest, email: string, name: string, secret: string): Promise<Page> {
  const mail = await request.newContext({ baseURL: mailpit });
  let token: string | undefined;
  await expect
    .poll(
      async () => {
        const search = await (await mail.get('/api/v1/search', { params: { query: `to:"${email}"` } })).json();
        const id = search.messages?.[0]?.ID as string | undefined;
        if (!id) return undefined;
        const message = await (await mail.get(`/api/v1/message/${id}`)).json();
        token = /\/accept-invitation\?token=([A-Za-z0-9_-]+)/.exec(message.Text as string)?.[1];
        return token;
      },
      { timeout: 60_000, message: 'the invitation email never arrived' },
    )
    .toBeTruthy();
  await mail.dispose();

  const context = await browser.newContext();
  await context.addInitScript(() => localStorage.setItem('mlbpp.language', 'en'));
  const page = await context.newPage();
  await page.goto(`/accept-invitation?token=${token}`);
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Join an organization');
  await page.getByLabel('Your name').fill(name);
  await page.getByLabel('Choose a password').fill(secret);
  await page.getByLabel('Confirm the new password').fill(secret);
  await page.getByRole('button', { name: 'Join' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Home');
  return page;
}

/**
 * Through the API, as the admin signed in on `page`: a configuration
 * `config` (the defaults, Standard workflow), a project `key` using it, the
 * Contributor and the project manager given their role on it, and a story
 * to do, unassigned, without remaining work. The configuration's id.
 */
async function seed(
  page: Page,
  seedData: { key: string; config: string; contributor: string; manager: string },
): Promise<string> {
  return page.evaluate(async ({ key, config, contributor, manager }) => {
    const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
    const headers = { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken };
    const call = async (path: string, method: string, body?: object, extra: Record<string, string> = {}) => {
      const response = await fetch(path, {
        method,
        headers: { ...headers, 'accept-language': 'en', ...extra },
        body: body ? JSON.stringify(body) : undefined,
      });
      if (response.status >= 300) throw new Error(`${method} ${path}: ${response.status} ${await response.text()}`);
      return response.json();
    };
    const created = (await call(
      '/api/v1/project-configs',
      'POST',
      { nameTranslations: { fr: `Développement ${key}`, en: config } },
      { 'idempotency-key': crypto.randomUUID() },
    )) as { id: string };
    const project = (await call('/api/v1/nodes', 'POST', { type: 'project', name: `Web ${key}`, key })) as { id: string };
    await call(`/api/v1/nodes/${project.id}/configuration`, 'PUT', { configId: created.id });

    const roles = (await call(`/api/v1/nodes/${project.id}/grantable-roles`, 'GET')) as {
      id: string;
      labelTranslations: Record<string, string>;
    }[];
    const role = (label: string) => {
      const found = roles.find((r) => r.labelTranslations['en'] === label);
      if (!found) throw new Error(`no role ${label}`);
      return found.id;
    };
    const account = async (email: string) => {
      const found = (await call(
        `/api/v1/nodes/${project.id}/grant-candidates?search=${encodeURIComponent(email)}`,
        'GET',
      )) as { kind: string; id: string; email?: string }[];
      const member = found.find((c) => c.kind === 'member' && c.email === email);
      if (!member) throw new Error(`no member ${email}`);
      return member.id;
    };
    await call(`/api/v1/nodes/${project.id}/grants`, 'POST', { roleId: role('Contributor'), accountId: await account(contributor) });
    await call(`/api/v1/nodes/${project.id}/grants`, 'POST', { roleId: role('Project manager'), accountId: await account(manager) });

    const form = (await call(`/api/v1/projects/${key}/issue-form`, 'GET')) as { types: { id: string; key: string }[] };
    const story = form.types.find((type) => type.key === 'story');
    await call(
      `/api/v1/projects/${key}/issues`,
      'POST',
      { summary: 'Checkout page', typeId: story?.id },
      { 'idempotency-key': crypto.randomUUID() },
    );
    return created.id;
  }, seedData);
}

test('a transition restricted to project managers, one requiring a field, one with post-functions and one with a screen, taken by a contributor and a project manager', async ({
  browser,
  playwright,
}) => {
  test.setTimeout(240_000);
  const run = Date.now().toString(36).toUpperCase().slice(-6);
  const key = `TR${run}`;
  const config = `Software ${run}`;
  const managerEmail = `e2e-manager-${Date.now()}@example.test`;
  const managerName = `E2E Manager ${run}`;
  const managerSecret = `manager passphrase ${Date.now()}`;
  const ticket = `${key}-1`;

  // A project manager of their own, invited and joined.
  const admin = await signIn(browser, adminEmail!, adminSecret!);
  await invite(admin, managerEmail);
  const manager = await join(browser, playwright.request, managerEmail, managerName, managerSecret);
  const configId = await seed(admin, { key, config, contributor: contributorEmail!, manager: managerEmail });

  await admin.goto(`/admin/configurations/${configId}`);
  await expect(admin.getByRole('heading', { level: 1 })).toHaveText(config);
  await admin.getByRole('tab', { name: 'Workflows' }).click();
  const row = (transition: string) =>
    admin.getByRole('row').filter({ has: admin.getByRole('button', { name: `Edit ${transition}`, exact: true }) });
  const edit = admin.getByRole('dialog', { name: 'Change the transition' });
  await expect(row('Validate')).toContainText('Open to everyone');

  // 1. Validate: project managers only.
  await admin.getByRole('button', { name: 'Edit Validate', exact: true }).click();
  await edit.getByRole('combobox', { name: 'Roles' }).click();
  await admin.getByRole('listbox', { name: 'Roles' }).getByRole('option', { name: 'Project manager', exact: true }).click();
  // A multiple select stays open: Escape closes it and leaves the dialog
  // open (Tab would focus the group search, whose suggestions cover Save).
  await admin.keyboard.press('Escape');
  await expect(admin.getByRole('listbox')).toHaveCount(0);
  await expect(edit).toBeVisible();
  await edit.getByRole('button', { name: 'Save' }).click();
  await expect(admin.getByRole('status')).toHaveText('Transition saved in “Standard workflow”.');
  await expect(edit).toHaveCount(0);

  // 2. Send to review: the remaining work filled in.
  await admin.getByRole('button', { name: 'Edit Send to review', exact: true }).click();
  await edit.getByRole('combobox', { name: 'Fields that must be filled in' }).click();
  await admin.getByRole('option', { name: 'Remaining work', exact: true }).click();
  await admin.keyboard.press('Escape');
  await expect(admin.getByRole('listbox')).toHaveCount(0);
  await expect(edit).toBeVisible();
  await edit.getByRole('button', { name: 'Save' }).click();
  await expect(edit).toHaveCount(0);

  // 3. Start: assigned to whoever takes it, then a comment.
  await admin.getByRole('button', { name: 'Edit Start', exact: true }).click();
  await edit.getByRole('button', { name: 'Add a post-function' }).click();
  await expect(edit.getByRole('combobox', { name: 'Post-function 1' })).toContainText('Assign the ticket');
  await edit.getByRole('combobox', { name: 'Assign to' }).click();
  await admin.getByRole('option', { name: 'Whoever takes the transition' }).click();
  await expect(edit.getByRole('combobox', { name: 'Assign to' })).toContainText('Whoever takes the transition');
  await edit.getByRole('button', { name: 'Add a post-function' }).click();
  await edit.getByRole('combobox', { name: 'Post-function 2' }).click();
  await admin.getByRole('option', { name: 'Add a comment' }).click();
  await edit.getByRole('textbox', { name: 'Comment' }).fill('Work started');
  expect(await accessibilityViolations(admin), 'post-functions of Start').toEqual([]);
  await edit.getByRole('button', { name: 'Save' }).click();
  await expect(edit).toHaveCount(0);

  // 4. A transition screen with the remaining work, shown before Reject.
  await admin.getByRole('tab', { name: 'Screens' }).click();
  await admin.getByRole('button', { name: 'New screen' }).click();
  const create = admin.getByRole('dialog', { name: 'New screen' });
  await expect(create.getByRole('combobox', { name: 'Shown' })).toContainText('Transition');
  await create.getByLabel('Name (Français)').fill('Motif du refus');
  await create.getByLabel('Name (English)').fill('Rejection reason');
  await create.getByRole('button', { name: 'Create' }).click();
  await expect(admin.getByRole('status')).toHaveText('Screen “Rejection reason” added to the draft.');
  const panel = admin.getByRole('region', { name: 'Edit “Rejection reason”' });
  await panel.getByRole('button', { name: 'Put Remaining work on the screen' }).click();
  await panel.getByRole('button', { name: 'Save' }).click();
  await expect(admin.getByRole('status')).toHaveText('Screen “Rejection reason” saved in the draft.');
  await admin.getByRole('tab', { name: 'Workflows' }).click();
  await admin.getByRole('button', { name: 'Edit Reject', exact: true }).click();
  await edit.getByRole('combobox', { name: 'Screen shown before it runs' }).click();
  await admin.getByRole('option', { name: 'Rejection reason' }).click();
  await edit.getByRole('button', { name: 'Save' }).click();
  await expect(edit).toHaveCount(0);

  // The table sums each transition's rules up.
  await expect(row('Validate')).toContainText('Only: Project manager');
  await expect(row('Send to review')).toContainText('Requires Remaining work');
  await expect(row('Start')).toContainText('Assigns to whoever takes it');
  await expect(row('Start')).toContainText('Adds a comment');
  await expect(row('Reject')).toContainText('Shows Rejection reason');
  expect(await accessibilityViolations(admin), 'transitions with their rules').toEqual([]);

  // Published to the project.
  await admin.getByRole('button', { name: 'Publish the changes' }).click();
  await admin.getByRole('dialog', { name: `Publish “${config}”?` }).getByRole('button', { name: 'Publish' }).click();
  await expect(admin.getByText('Version 2 is published to its project.', { exact: true })).toBeVisible();
  await admin.context().close();

  // 5. The contributor starts the story: in progress, assigned to them, commented by the workflow.
  const contributor = await signIn(browser, contributorEmail!, contributorSecret!);
  await contributor.goto(`/issues/${ticket}`);
  const assignee = (page: Page) => page.locator('.details .detail').filter({ hasText: 'Assignee' }).locator('dd');
  await expect(contributor.getByRole('heading', { level: 1 })).toHaveText('Checkout page');
  await expect(assignee(contributor)).toHaveText('Unassigned');
  await contributor.getByRole('button', { name: 'Start', exact: true }).click();
  await expect(contributor.getByRole('button', { name: 'Status: In progress. Change it' })).toBeVisible();
  await expect(assignee(contributor)).toHaveText('E2E Notified');
  await contributor.getByRole('tab', { name: 'Comments (1)' }).click();
  const comment = contributor.locator('app-issue-comments .comment');
  await expect(comment).toHaveCount(1);
  await expect(comment).toContainText('Work started');
  await expect(comment.locator('.meta')).toContainText('via the workflow');

  // 6. Send to review asks for the remaining work: refused while empty, then taken.
  await contributor.getByRole('button', { name: 'Status: In progress. Change it' }).click();
  await contributor.getByRole('menuitem', { name: /^Send to review/ }).click();
  const review = contributor.getByRole('dialog', { name: 'Send to review' });
  const remaining = review.getByRole('spinbutton', { name: /^Remaining work/ });
  await expect(remaining).toHaveValue('');
  // Material animates a field 300 ms after it shows: an error shown before
  // would be opaque, then start fading in while axe measures it.
  await expect(remaining.locator('xpath=ancestor::mat-form-field')).toHaveClass(/mat-form-field-animations-enabled/);
  await review.getByRole('button', { name: 'Send to review' }).click();
  // Refused in the dialog, the error under the field and read with it.
  await expect(remaining).toHaveAccessibleDescription('This field is required.');
  await expect(review).toBeVisible();
  await expect(contributor.locator('app-issue-status')).toContainText('In progress');
  // The error fades in: axe would measure its contrast half transparent.
  await expect
    .poll(() =>
      review.locator('mat-error').evaluate((error) => {
        let opacity = 1;
        for (let node: Element | null = error; node; node = node.parentElement) opacity *= Number(getComputedStyle(node).opacity);
        return opacity;
      }),
    )
    .toBe(1);
  expect(await accessibilityViolations(contributor), 'transition refused for an empty field').toEqual([]);
  await remaining.fill('3');
  await review.getByRole('button', { name: 'Send to review' }).click();
  await expect(review).toHaveCount(0);
  await expect(contributor.getByRole('button', { name: 'Status: In review. Change it' })).toBeVisible();
  await expect(contributor.locator('.details .detail').filter({ hasText: 'Remaining work' }).locator('dd')).toContainText('3 h');

  // 7. Validate is not offered to the contributor.
  await contributor.getByRole('button', { name: 'Status: In review. Change it' }).click();
  const offered = contributor.getByRole('menu');
  await expect(offered.getByRole('menuitem', { name: 'Reject → In progress' })).toBeVisible();
  await expect(offered.getByRole('menuitem', { name: 'Cancel → Cancelled' })).toBeVisible();
  await expect(offered.getByRole('menuitem')).toHaveCount(2);
  await expect(contributor.getByRole('button', { name: 'Validate', exact: true })).toHaveCount(0);
  await contributor.keyboard.press('Escape');
  await contributor.context().close();

  // 8. The project manager sees Validate and Reject; Reject shows its screen first.
  await manager.goto(`/issues/${ticket}`);
  await manager.getByRole('button', { name: 'Status: In review. Change it' }).click();
  const menu = manager.getByRole('menu');
  await expect(menu.getByRole('menuitem', { name: 'Validate → Done' })).toBeVisible();
  await expect(menu.getByRole('menuitem', { name: 'Reject → In progress' })).toBeVisible();
  await menu.getByRole('menuitem', { name: 'Reject → In progress' }).click();
  const reject = manager.getByRole('dialog', { name: 'Reject' });
  await expect(reject.getByText('The ticket goes to “In progress”.')).toBeVisible();
  await expect(reject.getByRole('spinbutton', { name: /^Remaining work/ })).toHaveValue('3');
  expect(await accessibilityViolations(manager), 'transition screen of Reject').toEqual([]);
  await reject.getByRole('button', { name: 'Reject' }).click();
  await expect(reject).toHaveCount(0);
  await expect(manager.getByRole('button', { name: 'Status: In progress. Change it' })).toBeVisible();
  await expect(assignee(manager)).toHaveText('E2E Notified');
  await manager.context().close();
});
