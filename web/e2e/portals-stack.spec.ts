/**
 * Portals on the production stack, nothing mocked (L13-US01): the tenant
 * admin creates a portal on a project, previews the draft, publishes it,
 * changes who reaches it, and a visitor without an account sees the effect
 * at /portal/<slug>; unpublished, it is not found again, then deleted. A
 * request type (L13-US02), added with the form the project's configuration
 * offers, is what the visitor chooses from.
 *
 * Runs with `just compose-e2e` only: deploy/tests/e2e.sh creates the admin
 * and passes E2E_ADMIN_EMAIL and E2E_ADMIN_SECRET.
 */
import { Page, expect, test } from '@playwright/test';

import { accessibilityViolations } from './fixtures';

const adminEmail = process.env['E2E_ADMIN_EMAIL'];
const adminSecret = process.env['E2E_ADMIN_SECRET'];

test.skip(!adminEmail || !adminSecret, 'needs the compose stack (just compose-e2e)');

async function signIn(page: Page) {
  await page.context().addInitScript(() => localStorage.setItem('mlbpp.language', 'en'));
  await page.goto('/sign-in');
  await page.getByLabel('Email').fill(adminEmail!);
  await page.getByLabel('Password').fill(adminSecret!);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Home');
}

/** A project, through the API, as the admin signed in on `page`. */
async function project(page: Page, key: string): Promise<void> {
  await page.evaluate(async (key) => {
    const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
    const response = await fetch('/api/v1/nodes', {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken },
      body: JSON.stringify({ type: 'project', name: `Project ${key}`, key }),
    });
    if (response.status !== 201) throw new Error(`project: ${response.status} ${await response.text()}`);
  }, key);
}

test('create a portal with a request type, publish it, set who reaches it, unpublish and delete it', async ({ browser }) => {
  test.setTimeout(120_000);
  const stamp = Date.now();
  const key = `PT${stamp.toString(36).toUpperCase().slice(-6)}`;
  const name = `E2E Portal ${stamp}`;
  const slug = `e2e-portal-${stamp}`;

  const admin = await (await browser.newContext()).newPage();
  await signIn(admin);
  await project(admin, key);

  // Created from the list: the address follows the name.
  await admin.getByRole('link', { name: 'Portals' }).click();
  await expect(admin.getByRole('heading', { level: 1 })).toHaveText('Portals');
  await admin.getByRole('button', { name: 'New portal' }).click();
  const dialog = admin.getByRole('dialog');
  await dialog.getByLabel('Name').fill(name);
  await expect(dialog.getByLabel('Address')).toHaveValue(slug);
  await dialog.getByRole('combobox', { name: 'Target project' }).click();
  await admin.getByRole('option', { name: `Project ${key} (${key})` }).click();
  await dialog.getByRole('button', { name: 'Create' }).click();
  await expect(admin).toHaveURL(/\/portals\/[0-9a-f-]+\/general$/);
  await expect(admin.getByRole('heading', { level: 1 })).toHaveText(name);
  await expect(admin.locator('.facts')).toContainText('Draft');
  // A new portal is internal: no request without an account, no sign-up.
  await expect(admin.getByRole('radio', { name: /^Internal/ })).toBeChecked();
  await expect(admin.getByRole('switch', { name: 'Allow requests without an account' })).toBeDisabled();
  expect(await accessibilityViolations(admin), 'portal settings').toEqual([]);

  // A request type, its form starting with the fields the configuration offers.
  await admin.locator('a[mat-tab-link]', { hasText: 'Request types' }).click();
  await expect(admin.getByRole('heading', { name: 'No request type yet' })).toBeVisible();
  await admin.getByRole('button', { name: 'Add' }).click();
  const editor = admin.getByRole('dialog');
  await expect(editor.getByRole('heading', { name: 'New request type' })).toBeVisible();
  await expect(editor.locator('li.field[data-key="builtin:summary"]')).toContainText('Always required');
  // Once opened, the dialog moves the focus to its first field: typing
  // before that sent the English name into the French field.
  await expect(editor.getByRole('textbox', { name: 'Name (Français)', exact: true })).toBeFocused();
  await editor.getByRole('textbox', { name: 'Name (Français)', exact: true }).fill('Signaler un incident');
  await editor.getByRole('textbox', { name: 'Name (English)', exact: true }).fill('Report an incident');
  await editor.getByRole('button', { name: 'Save' }).click();
  await expect(admin.getByRole('status').filter({ hasText: 'Report an incident is saved.' })).toBeVisible();
  await expect(admin.getByRole('row', { name: /Report an incident/ })).toBeVisible();
  expect(await accessibilityViolations(admin), 'request types').toEqual([]);
  // With a request type, the portal keeps its project.
  await admin.locator('a[mat-tab-link]', { hasText: 'General' }).click();
  await expect(admin.getByRole('combobox', { name: 'Target project' })).toBeDisabled();

  // A visitor without an account: the draft does not exist; the admin previews it.
  const visitor = await (await browser.newContext()).newPage();
  await visitor.context().addInitScript(() => localStorage.setItem('mlbpp.language', 'en'));
  await visitor.goto(`/portal/${slug}`);
  await expect(visitor.getByRole('heading', { name: 'Portal not found' })).toBeVisible();
  const preview = await admin.context().newPage();
  await preview.goto(`/portal/${slug}`);
  await expect(preview.getByRole('heading', { level: 1 })).toHaveText(name);
  await expect(preview.getByRole('status')).toContainText('Preview');
  await preview.close();

  // Published and internal: the visitor is asked to sign in.
  await admin.getByRole('button', { name: 'Publish' }).click();
  await expect(admin.getByRole('status').filter({ hasText: 'The portal is published: requesters can reach it.' })).toBeVisible();
  await expect(admin.getByRole('textbox', { name: 'Address' })).toBeDisabled();
  await visitor.reload();
  await expect(visitor.getByRole('heading', { name: 'Sign in to open this portal.' })).toBeVisible();

  // Public with requests without an account: the visitor gets in.
  await admin.getByRole('radio', { name: /^Public/ }).check();
  await admin.getByRole('switch', { name: 'Allow requests without an account' }).click();
  await admin.getByRole('button', { name: 'Save' }).click();
  await expect(admin.getByRole('status').filter({ hasText: 'The portal settings are saved.' })).toBeVisible();
  await visitor.reload();
  await expect(visitor.getByRole('heading', { level: 1 })).toHaveText(name);
  await expect(visitor.getByRole('heading', { name: 'Choose a request type' })).toBeVisible();
  await expect(visitor.locator('.request-type-name')).toHaveText(['Report an incident']);
  expect(await accessibilityViolations(visitor), 'portal').toEqual([]);

  // Unpublished: not found again; then deleted.
  await admin.getByRole('button', { name: 'Unpublish' }).click();
  await admin.getByRole('dialog').getByRole('button', { name: 'Unpublish' }).click();
  await expect(admin.getByRole('status').filter({ hasText: 'The portal is unpublished: requesters no longer reach it.' })).toBeVisible();
  await visitor.reload();
  await expect(visitor.getByRole('heading', { name: 'Portal not found' })).toBeVisible();
  await admin.getByRole('button', { name: 'Delete' }).click();
  await admin.getByRole('dialog').getByRole('button', { name: 'Delete' }).click();
  await expect(admin).toHaveURL(/\/portals$/);
  await expect(admin.getByRole('link', { name })).toHaveCount(0);
});
