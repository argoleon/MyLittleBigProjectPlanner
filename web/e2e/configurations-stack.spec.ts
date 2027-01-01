/**
 * Project configurations on the production stack, nothing mocked
 * (L04-US01 to US08): the tenant admin creates a configuration, moves two projects
 * to it from their settings, sees it shared by both, then detaches one,
 * which gets its own copy; a status removed from a shared configuration
 * has its tickets migrated by the worker before the draft is published.
 *
 * Runs with `just compose-e2e` only: deploy/tests/e2e.sh creates the admin
 * and passes E2E_ADMIN_EMAIL and E2E_ADMIN_SECRET.
 */
import { type Browser, type Page, expect, test } from '@playwright/test';

import { accessibilityViolations } from './fixtures';

const adminEmail = process.env['E2E_ADMIN_EMAIL'];
const adminSecret = process.env['E2E_ADMIN_SECRET'];

test.skip(!adminEmail || !adminSecret, 'needs the compose stack (just compose-e2e)');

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

/** Creates a project at the root of the hierarchy; the URL of its settings. */
async function project(page: Page, name: string, key: string): Promise<string> {
  await page.goto('/portfolios');
  await page.getByRole('button', { name: 'New node' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('combobox', { name: 'Type' }).click();
  await page.getByRole('option', { name: 'Project', exact: true }).click();
  await dialog.getByLabel('Name').fill(name);
  await dialog.getByLabel('Key').fill(key);
  await dialog.getByRole('button', { name: 'Create' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(`${name} · Settings`);
  return page.url().replace(/\/general$/, '');
}

/** Moves the project whose settings are at `url` to the configuration `name`. */
async function moveTo(page: Page, url: string, name: string) {
  await page.goto(`${url}/configuration`);
  await expect(page.locator('.uses')).toContainText('Default configuration');
  await page.getByRole('combobox', { name: 'Configuration' }).click();
  await page.getByRole('option', { name, exact: true }).click();
  await page.getByRole('button', { name: 'Move the project' }).click();
  await expect(page.getByRole('status')).toHaveText(`The project now uses “${name}”.`);
}

test('a configuration is shared by two projects, then one of them detaches with its own copy', async ({ browser }) => {
  test.setTimeout(120_000);
  const run = Date.now().toString(36).toUpperCase().slice(-6);
  const config = `Software ${run}`;
  const [first, second] = [`Platform ${run}`, `Portal ${run}`];

  const admin = await signIn(browser, adminEmail!, adminSecret!);
  const firstUrl = await project(admin, first, `P${run}`);
  const secondUrl = await project(admin, second, `Q${run}`);

  // Created from the administration, with a name in both languages.
  await admin.goto('/admin/configurations');
  await admin.getByRole('button', { name: 'New configuration' }).click();
  const dialog = admin.getByRole('dialog', { name: 'New project configuration' });
  // Opened: its first field has the focus, which would otherwise move while typing.
  await expect(dialog.getByLabel('Name (Français)')).toBeFocused();
  await dialog.getByLabel('Name (Français)').fill(`Logiciel ${run}`);
  await dialog.getByLabel('Name (English)').fill(config);
  await dialog.getByRole('button', { name: 'Create' }).click();
  await expect(admin.getByRole('heading', { level: 1 })).toHaveText(config);
  await expect(admin.getByText('Used by no project')).toBeVisible();

  // Both projects move to it: shared by two.
  await moveTo(admin, firstUrl, config);
  await moveTo(admin, secondUrl, config);
  await admin.getByRole('link', { name: config }).click();
  await expect(admin.getByText('Shared by 2 projects')).toBeVisible();
  await admin.getByRole('tab', { name: 'Projects (2)' }).click();
  await expect(admin.getByRole('row')).toHaveCount(3);
  expect(await accessibilityViolations(admin), 'projects of a configuration').toEqual([]);

  // The first one detaches: its own copy, the original keeps the second.
  await admin.getByRole('button', { name: `Detach ${first}` }).click();
  const detach = admin.getByRole('dialog', { name: `Detach ${first}` });
  await expect(detach.getByLabel('Name (English)')).toHaveValue(`${config} (P${run})`);
  await detach.getByRole('button', { name: 'Detach' }).click();
  await expect(admin.getByRole('status')).toHaveText(`${first} now uses its own configuration “${config} (P${run})”.`);
  await expect(admin.getByRole('tab', { name: 'Project (1)' })).toBeVisible();
  await expect(admin.getByRole('row')).toHaveCount(2);
  await admin.goto(`${firstUrl}/configuration`);
  await expect(admin.locator('.uses')).toHaveText(`This project uses ${config} (P${run})`);
  await expect(admin.getByText('Used by 1 project')).toBeVisible();

  await admin.context().close();
});

test('an issue type added to the draft reaches the projects once published', async ({ browser }) => {
  test.setTimeout(120_000);
  const run = Date.now().toString(36).toUpperCase().slice(-6);
  const config = `Support ${run}`;
  const identifiers = (page: Page) => page.locator('app-types-tab code');

  const admin = await signIn(browser, adminEmail!, adminSecret!);
  await admin.goto('/admin/configurations');
  await admin.getByRole('button', { name: 'New configuration' }).click();
  const dialog = admin.getByRole('dialog', { name: 'New project configuration' });
  await expect(dialog.getByLabel('Name (Français)')).toBeFocused();
  await dialog.getByLabel('Name (Français)').fill(`Assistance ${run}`);
  await dialog.getByLabel('Name (English)').fill(config);
  await dialog.getByRole('button', { name: 'Create' }).click();
  await expect(admin.getByRole('heading', { level: 1 })).toHaveText(config);

  // The default types, Epic at the top, Sub-task and Milestone at the bottom.
  await expect(identifiers(admin)).toHaveText(['epic', 'story', 'task', 'bug', 'subtask', 'milestone']);

  // A new type under Epic: it goes to the draft.
  await admin.getByRole('button', { name: 'New type' }).click();
  const panel = admin.getByRole('region', { name: 'New issue type' });
  await panel.getByLabel('Label (Français)').fill('Incident');
  await panel.getByLabel('Label (English)').fill('Incident');
  await panel.getByLabel('Identifier').fill('incident');
  // With the keyboard: the empty field's label lies over the middle of the select.
  await panel.getByRole('combobox', { name: 'Allowed parent types' }).focus();
  await admin.keyboard.press('Enter');
  await admin.getByRole('option', { name: 'Epic', exact: true }).click();
  await admin.keyboard.press('Escape');
  await panel.getByRole('button', { name: 'Save' }).click();
  await expect(admin.getByRole('status')).toHaveText('Type “Incident” saved in the draft.');
  await expect(admin.getByText('Unpublished draft · 1 change')).toBeVisible();
  await expect(identifiers(admin)).toHaveText(['epic', 'story', 'task', 'bug', 'subtask', 'milestone', 'incident']);
  expect(await accessibilityViolations(admin), 'types in the draft').toEqual([]);

  // Published: version 2, with the new type.
  await admin.getByRole('button', { name: 'Publish the changes' }).click();
  const publish = admin.getByRole('dialog', { name: `Publish “${config}”?` });
  await publish.getByRole('button', { name: 'Publish' }).click();
  await expect(admin.getByText('Version 2 is published.', { exact: true })).toBeVisible();
  await admin.reload();
  await expect(identifiers(admin)).toHaveText(['epic', 'story', 'task', 'bug', 'subtask', 'milestone', 'incident']);
  await expect(admin.getByText(/Unpublished draft/)).toHaveCount(0);

  await admin.context().close();
});

test('a status nothing leads to keeps the workflow from being published until a transition does', async ({ browser }) => {
  test.setTimeout(120_000);
  const run = Date.now().toString(36).toUpperCase().slice(-6);
  const config = `Delivery ${run}`;

  const admin = await signIn(browser, adminEmail!, adminSecret!);
  await admin.goto('/admin/configurations');
  await admin.getByRole('button', { name: 'New configuration' }).click();
  const dialog = admin.getByRole('dialog', { name: 'New project configuration' });
  await expect(dialog.getByLabel('Name (Français)')).toBeFocused();
  await dialog.getByLabel('Name (Français)').fill(`Livraison ${run}`);
  await dialog.getByLabel('Name (English)').fill(config);
  await dialog.getByRole('button', { name: 'Create' }).click();
  await expect(admin.getByRole('heading', { level: 1 })).toHaveText(config);
  await admin.getByRole('tab', { name: 'Workflows' }).click();

  // The standard workflow, followed by every default type.
  await expect(admin.getByRole('button', { name: /Epic, Story, Task, Bug, Sub-task/ })).toBeVisible();
  await expect(admin.getByRole('group', { name: 'Diagram of Standard workflow' })).toBeVisible();
  expect(await accessibilityViolations(admin), 'standard workflow').toEqual([]);

  // A new status: nothing leads to it yet.
  await admin.getByRole('button', { name: 'Add a status' }).click();
  const status = admin.getByRole('dialog', { name: 'New status' });
  await expect(status.getByLabel('Label (Français)')).toBeFocused();
  await status.getByLabel('Label (Français)').fill('En attente');
  await status.getByLabel('Label (English)').fill('On hold');
  await status.getByLabel('Identifier').fill('on_hold');
  await status.getByRole('combobox', { name: 'Category' }).focus();
  await admin.keyboard.press('Enter');
  await admin.getByRole('option', { name: 'In progress', exact: true }).click();
  await status.getByRole('button', { name: 'Save' }).click();
  await expect(admin.getByRole('status')).toHaveText('Status saved in “Standard workflow”.');
  await expect(admin.locator('.problems')).toContainText('nothing leads to “On hold” from the initial status.');

  // Publishing waits for it.
  await admin.getByRole('button', { name: 'Publish the changes' }).click();
  const publish = admin.getByRole('dialog', { name: `Publish “${config}”?` });
  await expect(publish.getByText('Workflows of the draft to fix first:')).toBeVisible();
  await expect(publish.getByRole('button', { name: 'Publish' })).toBeDisabled();
  await admin.keyboard.press('Escape');

  // A transition to it, from In progress: ready, and published.
  await admin.getByRole('button', { name: 'Add a transition' }).click();
  const transition = admin.getByRole('dialog', { name: 'New transition' });
  await expect(transition.getByLabel('Transition (Français)')).toBeFocused();
  await transition.getByLabel('Transition (Français)').fill('Mettre en attente');
  await transition.getByLabel('Transition (English)').fill('Put on hold');
  await transition.getByRole('combobox', { name: 'From' }).focus();
  await admin.keyboard.press('Enter');
  await admin.getByRole('listbox', { name: 'From' }).getByRole('option', { name: 'In progress', exact: true }).click();
  await transition.getByRole('combobox', { name: 'To' }).focus();
  await admin.keyboard.press('Enter');
  await admin.getByRole('listbox', { name: 'To' }).getByRole('option', { name: 'On hold', exact: true }).click();
  await transition.getByRole('button', { name: 'Save' }).click();
  await expect(admin.getByRole('status')).toHaveText('Transition saved in “Standard workflow”.');
  await expect(admin.locator('.problems')).toHaveCount(0);
  await admin.getByRole('button', { name: 'Publish the changes' }).click();
  await publish.getByRole('button', { name: 'Publish' }).click();
  await expect(admin.getByText('Version 2 is published.', { exact: true })).toBeVisible();

  await admin.context().close();
});

test('a custom field with its rules is published, then a value of it is deactivated, not removed', async ({ browser }) => {
  test.setTimeout(120_000);
  const run = Date.now().toString(36).toUpperCase().slice(-6);
  const config = `Operations ${run}`;

  const admin = await signIn(browser, adminEmail!, adminSecret!);
  await admin.goto('/admin/configurations');
  await admin.getByRole('button', { name: 'New configuration' }).click();
  const dialog = admin.getByRole('dialog', { name: 'New project configuration' });
  await expect(dialog.getByLabel('Name (Français)')).toBeFocused();
  await dialog.getByLabel('Name (Français)').fill(`Exploitation ${run}`);
  await dialog.getByLabel('Name (English)').fill(config);
  await dialog.getByRole('button', { name: 'Create' }).click();
  await expect(admin.getByRole('heading', { level: 1 })).toHaveText(config);
  await admin.getByRole('tab', { name: 'Fields' }).click();

  // The system fields of every configuration.
  await expect(admin.locator('app-fields-tab code')).toHaveText(['story_points', 'remaining', 'original_estimate']);
  await expect(admin.locator('app-fields-tab .system')).toHaveCount(3);

  // Application, a single select on bugs, required at their creation.
  await admin.getByRole('button', { name: 'New field' }).click();
  const panel = admin.getByRole('region', { name: 'New field' });
  await panel.getByLabel('Label (Français)').fill('Application');
  await panel.getByLabel('Label (English)').fill('Application');
  await panel.getByLabel('Identifier').fill('application');
  await panel.getByRole('combobox', { name: 'Type', exact: true }).focus();
  await admin.keyboard.press('Enter');
  await admin.getByRole('option', { name: 'Single select' }).click();
  await panel.getByLabel('Value 1 (Français)').fill('Annuaire');
  await panel.getByLabel('Value 1 (English)').fill('Directory');
  await panel.getByRole('button', { name: 'Add a value' }).click();
  await panel.getByLabel('Value 2 (Français)').fill('Messagerie');
  await panel.getByLabel('Value 2 (English)').fill('Mail');
  await panel.getByRole('combobox', { name: 'Issue types of the field' }).focus();
  await admin.keyboard.press('Enter');
  await admin.getByRole('option', { name: 'Bug', exact: true }).click();
  await admin.keyboard.press('Escape');
  await panel.getByRole('button', { name: 'Bug, Creation: Visible' }).click();
  await expect(panel.getByRole('button', { name: 'Bug, Creation: Required' })).toBeVisible();
  await panel.getByRole('button', { name: 'Save' }).click();
  await expect(admin.getByRole('status')).toHaveText('Field “Application” saved in the draft.');
  await expect(admin.locator('app-fields-tab code')).toHaveText(['story_points', 'remaining', 'original_estimate', 'application']);
  expect(await accessibilityViolations(admin), 'field panel').toEqual([]);

  // Published: version 2, with the field and its rule.
  await admin.getByRole('button', { name: 'Publish the changes' }).click();
  const publish = admin.getByRole('dialog', { name: `Publish “${config}”?` });
  await publish.getByRole('button', { name: 'Publish' }).click();
  await expect(admin.getByText('Version 2 is published.', { exact: true })).toBeVisible();
  await admin.reload();
  await admin.getByRole('button', { name: 'Edit Application' }).click();
  const edit = admin.getByRole('region', { name: 'Edit “Application”' });
  await expect(edit.getByRole('button', { name: 'Bug, Creation: Required' })).toBeVisible();

  // Mail is published: removing it deactivates it, and it stays.
  await edit.getByRole('button', { name: 'Actions of value 2' }).click();
  await admin.getByRole('menuitem', { name: 'Deactivate' }).click();
  await edit.getByRole('button', { name: 'Save' }).click();
  await expect(admin.getByRole('status')).toHaveText('Field “Application” saved in the draft.');
  await expect(edit.getByText('Deactivated: no longer offered, kept on the tickets that have it.')).toBeVisible();
  await expect(edit.getByLabel('Value 2 (English)')).toHaveValue('Mail');

  await admin.context().close();
});

test('a transition restricted to a role, requiring a field and assigning its taker is published with its rules', async ({ browser }) => {
  test.setTimeout(120_000);
  const run = Date.now().toString(36).toUpperCase().slice(-6);
  const config = `Review ${run}`;

  const admin = await signIn(browser, adminEmail!, adminSecret!);
  await admin.goto('/admin/configurations');
  await admin.getByRole('button', { name: 'New configuration' }).click();
  const dialog = admin.getByRole('dialog', { name: 'New project configuration' });
  await expect(dialog.getByLabel('Name (Français)')).toBeFocused();
  await dialog.getByLabel('Name (Français)').fill(`Revue ${run}`);
  await dialog.getByLabel('Name (English)').fill(config);
  await dialog.getByRole('button', { name: 'Create' }).click();
  await expect(admin.getByRole('heading', { level: 1 })).toHaveText(config);
  await admin.getByRole('tab', { name: 'Workflows' }).click();
  const validate = admin.getByRole('row', { name: /Validate/ });
  await expect(validate).toContainText('Open to everyone');

  // Validate: one role, the remaining work filled in, assigned to whoever validates.
  await admin.getByRole('button', { name: 'Edit Validate' }).click();
  const edit = admin.getByRole('dialog', { name: 'Change the transition' });
  await edit.getByRole('combobox', { name: 'Roles' }).click();
  const role = admin.getByRole('listbox', { name: 'Roles' }).getByRole('option').first();
  const roleName = (await role.textContent())!.trim();
  await role.click();
  // A multiple select stays open: Escape closes it and leaves the dialog open.
  // (Tab would move to "Add a group", whose suggestions open once the tenant
  // has groups.)
  await admin.keyboard.press('Escape');
  await expect(admin.getByRole('listbox')).toHaveCount(0);
  await expect(edit).toBeVisible();
  await edit.getByRole('combobox', { name: 'Fields that must be filled in' }).click();
  await admin.getByRole('option', { name: 'Remaining work' }).click();
  await admin.keyboard.press('Tab');
  await expect(admin.getByRole('listbox')).toHaveCount(0);
  await edit.getByRole('button', { name: 'Add a post-function' }).click();
  await expect(edit.getByRole('combobox', { name: 'Assign to' })).toContainText('Whoever takes the transition');
  expect(await accessibilityViolations(admin), 'transition rules').toEqual([]);
  await edit.getByRole('button', { name: 'Save' }).click();
  await expect(admin.getByRole('status')).toHaveText('Transition saved in “Standard workflow”.');
  await expect(validate).toContainText(`Only: ${roleName}`);
  await expect(validate).toContainText('Requires Remaining work');
  await expect(validate).toContainText('Assigns to whoever takes it');

  // Published: the projects' version has them.
  await admin.getByRole('button', { name: 'Publish the changes' }).click();
  const publish = admin.getByRole('dialog', { name: `Publish “${config}”?` });
  await publish.getByRole('button', { name: 'Publish' }).click();
  await expect(admin.getByText('Version 2 is published.', { exact: true })).toBeVisible();
  await admin.reload();
  await expect(admin.getByRole('row', { name: /Validate/ })).toContainText('Requires Remaining work');

  await admin.context().close();
});

test('a transition screen shown by Reject cannot be removed until Reject lets it go', async ({ browser }) => {
  test.setTimeout(120_000);
  const run = Date.now().toString(36).toUpperCase().slice(-6);
  const config = `Triage ${run}`;

  const admin = await signIn(browser, adminEmail!, adminSecret!);
  await admin.goto('/admin/configurations');
  await admin.getByRole('button', { name: 'New configuration' }).click();
  const dialog = admin.getByRole('dialog', { name: 'New project configuration' });
  await expect(dialog.getByLabel('Name (Français)')).toBeFocused();
  await dialog.getByLabel('Name (Français)').fill(`Tri ${run}`);
  await dialog.getByLabel('Name (English)').fill(config);
  await dialog.getByRole('button', { name: 'Create' }).click();
  await expect(admin.getByRole('heading', { level: 1 })).toHaveText(config);

  // The general screens, then a transition screen with the remaining work.
  await admin.getByRole('tab', { name: 'Screens' }).click();
  await expect(admin.locator('app-screens-tab button.item')).toHaveCount(2);
  await admin.getByRole('button', { name: 'New screen' }).click();
  const create = admin.getByRole('dialog', { name: 'New screen' });
  await create.getByLabel('Name (Français)').fill('Motif du refus');
  await create.getByLabel('Name (English)').fill('Rejection reason');
  await create.getByRole('button', { name: 'Create' }).click();
  await expect(admin.getByRole('status')).toHaveText('Screen “Rejection reason” added to the draft.');
  const panel = admin.getByRole('region', { name: 'Edit “Rejection reason”' });
  await panel.getByRole('button', { name: 'Put Remaining work on the screen' }).click();
  await panel.getByRole('button', { name: 'Save' }).click();
  await expect(admin.getByRole('status')).toHaveText('Screen “Rejection reason” saved in the draft.');
  expect(await accessibilityViolations(admin), 'screen editor').toEqual([]);

  // Reject shows it.
  await admin.getByRole('tab', { name: 'Workflows' }).click();
  await admin.getByRole('button', { name: 'Edit Reject' }).click();
  const edit = admin.getByRole('dialog', { name: 'Change the transition' });
  await edit.getByRole('combobox', { name: 'Screen shown before it runs' }).click();
  await admin.getByRole('option', { name: 'Rejection reason' }).click();
  await edit.getByRole('button', { name: 'Save' }).click();
  await expect(admin.getByRole('row', { name: /Reject/ })).toContainText('Shows Rejection reason');

  // Kept while Reject shows it, naming it.
  await admin.getByRole('tab', { name: 'Screens' }).click();
  await admin.getByRole('button', { name: /Rejection reason/ }).click();
  await expect(admin.getByRole('button', { name: /Rejection reason/ })).toContainText('Shown by Reject');
  await panel.getByRole('button', { name: 'Remove' }).click();
  await admin.getByRole('dialog').getByRole('button', { name: 'Remove' }).click();
  await expect(panel.getByRole('alert')).toContainText('Shown by: Reject (Standard workflow).');

  await admin.context().close();
});

test('ticket created notifies the reporter and the project managers once published', async ({ browser }) => {
  test.setTimeout(120_000);
  const run = Date.now().toString(36).toUpperCase().slice(-6);
  const config = `Alerts ${run}`;

  const admin = await signIn(browser, adminEmail!, adminSecret!);
  await admin.goto('/admin/configurations');
  await admin.getByRole('button', { name: 'New configuration' }).click();
  const dialog = admin.getByRole('dialog', { name: 'New project configuration' });
  await expect(dialog.getByLabel('Name (Français)')).toBeFocused();
  await dialog.getByLabel('Name (Français)').fill(`Alertes ${run}`);
  await dialog.getByLabel('Name (English)').fill(config);
  await dialog.getByRole('button', { name: 'Create' }).click();
  await expect(admin.getByRole('heading', { level: 1 })).toHaveText(config);

  // The defaults.
  await admin.getByRole('tab', { name: 'Notifications' }).click();
  const created = admin.getByRole('row', { name: /Ticket created/ });
  await expect(created).toContainText('Reporter');
  await expect(created).toContainText('Watchers');

  // The reporter and the project managers only.
  await admin.getByRole('button', { name: 'Edit whom “Ticket created” notifies' }).click();
  const edit = admin.getByRole('dialog', { name: 'Whom “Ticket created” notifies' });
  await edit.getByRole('checkbox', { name: 'Assignee' }).uncheck();
  await edit.getByRole('checkbox', { name: 'Watchers' }).uncheck();
  await edit.getByRole('combobox', { name: 'Roles on the project' }).click();
  await admin.getByRole('option', { name: 'Project manager' }).click();
  // Escape, not Tab: Tab would move to the groups field, whose suggestions
  // open once the tenant has groups.
  await admin.keyboard.press('Escape');
  await expect(admin.getByRole('listbox')).toHaveCount(0);
  await expect(edit).toBeVisible();
  expect(await accessibilityViolations(admin), 'notification dialog').toEqual([]);
  await edit.getByRole('button', { name: 'Save' }).click();
  await expect(admin.getByRole('status')).toHaveText('Notifications of “Ticket created” saved in the draft.');
  await expect(created).toContainText('Project manager');
  await expect(created).not.toContainText('Watchers');

  // Published: the projects' version has it.
  await admin.getByRole('button', { name: 'Publish the changes' }).click();
  const publish = admin.getByRole('dialog', { name: `Publish “${config}”?` });
  await publish.getByRole('button', { name: 'Publish' }).click();
  await expect(admin.getByText('Version 2 is published.', { exact: true })).toBeVisible();
  await admin.reload();
  await expect(admin.getByRole('row', { name: /Ticket created/ })).toContainText('Project manager');

  await admin.context().close();
});

/**
 * Creates a story in each project of `codes` through the API, as the admin
 * signed in on `page`, and runs `transition` on it unless null; their keys.
 */
async function stories(page: Page, codes: readonly string[], transition: string | null): Promise<string[]> {
  return page.evaluate(
    async ({ codes, transition }) => {
      const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
      const headers = { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken };
      const created: string[] = [];
      for (const code of codes) {
        const form = (await (await fetch(`/api/v1/projects/${code}/issue-form`)).json()) as {
          types: { id: string; key: string }[];
        };
        const story = form.types.find((type) => type.key === 'story');
        const response = await fetch(`/api/v1/projects/${code}/issues`, {
          method: 'POST',
          headers: { ...headers, 'idempotency-key': crypto.randomUUID() },
          body: JSON.stringify({ summary: `Story of ${code}`, typeId: story?.id }),
        });
        if (response.status !== 201) throw new Error(`creation in ${code}: ${response.status}`);
        const issue = (await response.json()) as { key: string };
        if (transition) {
          const offered = (await (await fetch(`/api/v1/issues/${issue.key}/transitions`)).json()) as { id: string; name: string }[];
          const ran = await fetch(`/api/v1/issues/${issue.key}/transitions`, {
            method: 'POST',
            headers: { ...headers, 'if-match': '*' },
            body: JSON.stringify({ transitionId: offered.find((offer) => offer.name === transition)?.id }),
          });
          if (ran.status !== 200) throw new Error(`${transition} on ${issue.key}: ${ran.status}`);
        }
        created.push(issue.key);
      }
      return created;
    },
    { codes: [...codes], transition },
  );
}

test('a status removed from a shared configuration is mapped, its tickets migrated, then the draft published', async ({ browser }) => {
  test.setTimeout(180_000);
  const run = Date.now().toString(36).toUpperCase().slice(-6);
  const config = `Support ${run}`;
  const [first, second] = [`Helpdesk ${run}`, `Hotline ${run}`];
  const [firstCode, secondCode] = [`H${run}`, `L${run}`];

  // Two projects share the configuration, with a cancelled story each, and
  // a story still to do.
  const admin = await signIn(browser, adminEmail!, adminSecret!);
  const firstUrl = await project(admin, first, firstCode);
  const secondUrl = await project(admin, second, secondCode);
  await admin.goto('/admin/configurations');
  await admin.getByRole('button', { name: 'New configuration' }).click();
  const dialog = admin.getByRole('dialog', { name: 'New project configuration' });
  await expect(dialog.getByLabel('Name (Français)')).toBeFocused();
  await dialog.getByLabel('Name (Français)').fill(`Assistance ${run}`);
  await dialog.getByLabel('Name (English)').fill(config);
  await dialog.getByRole('button', { name: 'Create' }).click();
  await expect(admin.getByRole('heading', { level: 1 })).toHaveText(config);
  const configUrl = admin.url();
  await moveTo(admin, firstUrl, config);
  await moveTo(admin, secondUrl, config);
  const cancelled = await stories(admin, [firstCode, secondCode], 'Cancel');
  const [todo] = await stories(admin, [firstCode], null);

  // The draft removes "Cancelled".
  await admin.goto(configUrl);
  await admin.getByRole('tab', { name: 'Workflows' }).click();
  await admin.getByRole('button', { name: 'Remove Cancelled' }).click();
  await admin.getByRole('dialog', { name: 'Remove the status “Cancelled”?' }).getByRole('button', { name: 'Remove' }).click();
  await expect(admin.getByRole('status')).toHaveText('Status “Cancelled” removed from the draft.');

  // Publishing asks to migrate the two cancelled tickets first.
  await admin.getByRole('button', { name: 'Publish the changes' }).click();
  await admin.getByRole('dialog', { name: `Publish “${config}”?` }).getByRole('button', { name: 'Map and migrate' }).click();
  const wizard = admin.getByRole('dialog', { name: 'Migrate the tickets' });
  await expect(wizard.getByRole('row', { name: /Cancelled/ }).getByRole('cell').first()).toHaveText('2');
  // Same category: Done is suggested.
  await expect(wizard.getByRole('combobox', { name: 'New value for Cancelled' })).toContainText('Done');
  await expect(wizard.getByText(firstCode, { exact: true })).toBeVisible();
  await expect(wizard.getByText(secondCode, { exact: true })).toBeVisible();
  await admin.waitForFunction(() => document.getAnimations().every((a) => a.playState !== 'running'));
  expect(await accessibilityViolations(admin), 'migration wizard').toEqual([]);
  await wizard.getByRole('button', { name: 'Migrate 2 tickets' }).click();

  // The worker moves them, then publishes: both dialogs close.
  await expect(admin.getByRole('dialog')).toHaveCount(0, { timeout: 30_000 });
  await expect(admin.getByText('Version 2 is published to its 2 projects.')).toBeVisible();

  // Each cancelled ticket is now done, the system telling so in its history.
  for (const ticket of cancelled) {
    await admin.goto(`/issues/${ticket}`);
    await expect(admin.locator('app-issue-status')).toContainText('Done');
    await admin.getByRole('tab', { name: 'Activity' }).click();
    const latest = admin.locator('app-issue-activity .entry').first();
    await expect(latest).toContainText('The system');
    await expect(latest.locator('.sentence')).toContainText('changed the status: Cancelled → Done');
  }
  // The story to do stays as it was.
  await admin.goto(`/issues/${todo}`);
  await expect(admin.locator('app-issue-status')).toContainText('To do');
  await admin.getByRole('tab', { name: 'Activity' }).click();
  await expect(admin.locator('app-issue-activity .entry')).toHaveCount(1);

  await admin.context().close();
});
