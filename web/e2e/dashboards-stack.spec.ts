/**
 * A personal dashboard on the production stack, nothing mocked (L14-US01):
 * the tenant admin creates a dashboard, adds two "My tickets" gadgets from
 * the catalog, the ticket assigned to them listed; moves one and widens it
 * from the keyboard only, the change saved and still there once the page is
 * read again; `/dashboards` then opens the dashboard viewed last; a gadget
 * removed once confirmed, then the dashboard deleted. axe passes.
 *
 * L14-US02: a counter and a chart fed by a query; an invalid query refused
 * in the settings, nothing saved; the chart's counts as a table; a ticket
 * created elsewhere counted live (real-time events), the page not reloaded.
 *
 * L14-US03: a sprint burndown on a Scrum board's active sprint, as a chart
 * then a table, its "Detail" opening the board's reports; a team's workload
 * mini-heatmap over four weeks, then made narrow to show its key figures.
 *
 * L14-US04: a dashboard with a counter and a chart shared read only, from
 * the Share dialog, with a group holding the viewer of the stack; they see
 * it without edit controls, its gadgets counting only what they may see; a
 * gadget added by the owner appears for them live, and once the share is
 * revoked the dashboard is no longer available to them.
 *
 * Runs with `just compose-e2e` only: deploy/tests/e2e.sh creates the admin
 * and the viewer, and passes E2E_ADMIN_* and E2E_VIEWER_*.
 */
import { type Page, expect, test } from '@playwright/test';

import { accessibilityViolations } from './fixtures';

const adminEmail = process.env['E2E_ADMIN_EMAIL'];
const adminSecret = process.env['E2E_ADMIN_SECRET'];
const viewerEmail = process.env['E2E_VIEWER_EMAIL'];
const viewerSecret = process.env['E2E_VIEWER_SECRET'];

test.skip(!adminEmail || !adminSecret, 'needs the compose stack (just compose-e2e)');

async function signIn(page: Page, email: string, secret: string) {
  await page.context().addInitScript(() => localStorage.setItem('mlbpp.language', 'en'));
  await page.goto('/sign-in');
  await page.getByLabel('Email').fill(email);
  await page.getByLabel('Password').fill(secret);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Home');
}

/** Through the API, as the admin signed in on `page`: the project `key` with a ticket assigned to the admin; its key. */
async function assignedTicket(page: Page, key: string, summary: string): Promise<string> {
  return page.evaluate(
    async ({ key, summary }) => {
      const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string; account: { id: string } };
      const headers = { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken };
      const created = await fetch('/api/v1/nodes', {
        method: 'POST',
        headers,
        body: JSON.stringify({ type: 'project', name: `Dashboard project ${key}`, key }),
      });
      if (created.status !== 201) throw new Error(`project: ${created.status} ${await created.text()}`);
      const form = (await (await fetch(`/api/v1/projects/${key}/issue-form`)).json()) as { types: { id: string; key: string }[] };
      const story = form.types.find((type) => type.key === 'story');
      const response = await fetch(`/api/v1/projects/${key}/issues`, {
        method: 'POST',
        headers: { ...headers, 'idempotency-key': crypto.randomUUID() },
        body: JSON.stringify({ summary, typeId: story?.id, priority: 'highest', assigneeId: session.account.id }),
      });
      if (response.status !== 201) throw new Error(`ticket: ${response.status} ${await response.text()}`);
      return ((await response.json()) as { key: string }).key;
    },
    { key, summary },
  );
}

/** Through the API, as the admin signed in on `page`: a new dashboard named `name`; its id. */
async function newDashboard(page: Page, name: string): Promise<string> {
  return page.evaluate(async (name) => {
    const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
    const response = await fetch('/api/v1/dashboards', {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken, 'idempotency-key': crypto.randomUUID() },
      body: JSON.stringify({ name }),
    });
    if (response.status !== 201) throw new Error(`dashboard: ${response.status} ${await response.text()}`);
    return ((await response.json()) as { id: string }).id;
  }, name);
}

/** Through the API, as the admin signed in on `page`: one more ticket in the project `key`. */
async function anotherTicket(page: Page, key: string, summary: string): Promise<void> {
  await page.evaluate(
    async ({ key, summary }) => {
      const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
      const form = (await (await fetch(`/api/v1/projects/${key}/issue-form`)).json()) as { types: { id: string; key: string }[] };
      const response = await fetch(`/api/v1/projects/${key}/issues`, {
        method: 'POST',
        headers: { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken, 'idempotency-key': crypto.randomUUID() },
        body: JSON.stringify({ summary, typeId: form.types.find((type) => type.key === 'story')?.id, priority: 'medium' }),
      });
      if (response.status !== 201) throw new Error(`ticket: ${response.status} ${await response.text()}`);
    },
    { key, summary },
  );
}

/**
 * Through the API, as the admin signed in on `page`: the project `key` with
 * a ticket in the active sprint of its Scrum board, and a team with one
 * resource. The names of the board, its project, the team and the resource.
 */
async function agileAndTeam(page: Page, key: string): Promise<{ board: string; project: string; team: string; resource: string }> {
  return page.evaluate(async (key) => {
    const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
    const headers = { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken };
    const send = async (method: string, url: string, body: object, extra: Record<string, string> = {}) => {
      const response = await fetch(url, { method, headers: { ...headers, ...extra }, body: JSON.stringify(body) });
      if (response.status >= 300) throw new Error(`${url}: ${response.status} ${await response.text()}`);
      return response.status === 204 ? null : ((await response.json()) as { id: string });
    };
    const day = (offset: number) => {
      const date = new Date();
      date.setDate(date.getDate() + offset);
      return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, '0')}-${String(date.getDate()).padStart(2, '0')}`;
    };
    const names = { board: `Scrum ${key}`, project: `Agile project ${key}`, team: `Team ${key}`, resource: `Developer ${key}` };
    const project = await send('POST', '/api/v1/nodes', { type: 'project', name: names.project, key });
    const form = (await (await fetch(`/api/v1/projects/${key}/issue-form`)).json()) as { types: { id: string; key: string }[] };
    const story = form.types.find((type) => type.key === 'story');
    const issue = await send(
      'POST',
      `/api/v1/projects/${key}/issues`,
      { summary: `Burn me ${key}`, typeId: story?.id, priority: 'medium' },
      { 'idempotency-key': crypto.randomUUID() },
    );
    const board = await send('POST', '/api/v1/boards', { nodeId: project!.id, name: names.board, kind: 'scrum', filter: `project = ${key}` });
    const sprint = await send('POST', `/api/v1/boards/${board!.id}/sprints`, {});
    await send('POST', `/api/v1/boards/${board!.id}/backlog/moves`, { issueId: issue!.id, sprintId: sprint!.id });
    await send('POST', `/api/v1/sprints/${sprint!.id}/start`, { startDate: day(-1), endDate: day(9) }, { 'if-match': '*' });
    const team = await send('POST', '/api/v1/teams', { nameTranslations: { en: names.team, fr: `Équipe ${key}` } });
    const resource = await send('POST', '/api/v1/resources', { kind: 'generic', displayName: names.resource });
    await send('PUT', `/api/v1/teams/${team!.id}/members/${resource!.id}`, {});
    return names;
  }, key);
}

/** Deletes the dashboard `id` through the API; the status answered. */
async function deleteDashboard(page: Page, id: string): Promise<number> {
  return page.evaluate(async (id) => {
    const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
    const dashboard = (await (await fetch(`/api/v1/dashboards/${id}`)).json()) as { version: number };
    const response = await fetch(`/api/v1/dashboards/${id}`, {
      method: 'DELETE',
      headers: { 'x-csrf-token': session.csrfToken, 'if-match': `"${dashboard.version}"` },
    });
    return response.status;
  }, id);
}

/** Through the API, as the admin signed in on `page`: the group `name` holding the member `email`. */
async function groupOf(page: Page, name: string, email: string): Promise<void> {
  await page.evaluate(
    async ({ name, email }) => {
      const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
      const headers = { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken };
      const members = (await (await fetch(`/api/v1/tenant/members?search=${encodeURIComponent(email)}`)).json()) as {
        items: { accountId: string; email: string }[];
      };
      const member = members.items.find((m) => m.email === email);
      if (!member) throw new Error(`no member ${email}`);
      const created = await fetch('/api/v1/tenant/groups', { method: 'POST', headers, body: JSON.stringify({ name }) });
      if (created.status !== 201) throw new Error(`group: ${created.status} ${await created.text()}`);
      const group = (await created.json()) as { id: string };
      const added = await fetch(`/api/v1/tenant/groups/${group.id}/members/${member.accountId}`, { method: 'PUT', headers });
      if (added.status >= 300) throw new Error(`group member: ${added.status} ${await added.text()}`);
    },
    { name, email },
  );
}

/** Opens the menu of gadget `index` and runs its item `name`, from the keyboard only. */
async function gadgetAction(page: Page, index: number, name: string) {
  await page.locator('.gadget-menu').nth(index).focus();
  await page.keyboard.press('Enter');
  const item = page.getByRole('menuitem', { name });
  await expect(item).toBeVisible();
  await item.focus();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('menu')).toHaveCount(0);
}

/** Waits for the layout of the dashboard shown to be saved. */
async function saved(page: Page) {
  await page.waitForResponse((r) => /\/api\/v1\/dashboards\/[^/]+$/.test(r.url()) && r.request().method() === 'PUT' && r.ok());
}

test('a dashboard gets gadgets, laid out from the keyboard and kept, then goes', async ({ page }) => {
  test.setTimeout(120_000);
  // Unique per run: the stack keeps its data.
  const run = Date.now().toString(36).toUpperCase().slice(-5);
  const name = `Steering ${run}`;
  await signIn(page, adminEmail!, adminSecret!);
  const ticket = await assignedTicket(page, `DB${run}`, `Prepare the steering ${run}`);

  // A new dashboard, from the page's menu (the admin may have others from earlier runs).
  await page.goto('/dashboards');
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Dashboards');
  const createFirst = page.getByRole('button', { name: 'New dashboard' });
  if (await createFirst.isVisible()) {
    await createFirst.click();
  } else {
    await page.getByRole('button', { name: 'Dashboard actions' }).click();
    await page.getByRole('menuitem', { name: 'New dashboard' }).click();
  }
  await page.getByRole('dialog').getByLabel('Name').fill(name);
  await page.getByRole('dialog').getByRole('button', { name: 'Create' }).click();
  await expect(page).toHaveURL(/\/dashboards\/[0-9a-f-]{36}$/);
  const url = page.url();
  await expect(page.getByLabel('Dashboard', { exact: true })).toContainText(name);
  await expect(page.getByText('No gadget yet')).toBeVisible();

  // Two "My tickets" gadgets from the catalog, each listing the ticket assigned to the admin.
  for (let i = 1; i <= 2; i++) {
    await page.getByRole('button', { name: 'Add a gadget' }).click();
    await page.getByRole('dialog').getByRole('button', { name: /My tickets/ }).click();
    await expect(page.locator('.gadget')).toHaveCount(i);
  }
  const gadgets = page.locator('.gadget');
  await expect(gadgets.first().locator('.ticket .key', { hasText: ticket })).toBeVisible();
  const [first, second] = [await gadgets.nth(0).getAttribute('data-gadget'), await gadgets.nth(1).getAttribute('data-gadget')];
  expect(await accessibilityViolations(page)).toEqual([]);

  // Keyboard only: the first one moved after the second, then widened.
  const moved = saved(page);
  await gadgetAction(page, 0, 'Move later');
  await moved;
  await expect(gadgets.nth(1)).toHaveAttribute('data-gadget', first!);
  await expect(page.locator(`[data-gadget="${first}"] .gadget-menu`)).toBeFocused();
  const widened = saved(page);
  await gadgetAction(page, 1, 'Wider');
  await widened;
  await expect(gadgets.nth(1)).toHaveAttribute('style', /--width: 3/);

  // Kept once read again; /dashboards opens the dashboard viewed last.
  await page.goto('/dashboards');
  await expect(page.getByLabel('Dashboard', { exact: true })).toContainText(name);
  await expect(gadgets).toHaveCount(2);
  expect([await gadgets.nth(0).getAttribute('data-gadget'), await gadgets.nth(1).getAttribute('data-gadget')]).toEqual([second, first]);
  await expect(gadgets.nth(1)).toHaveAttribute('style', /--width: 3/);

  // A gadget removed once confirmed, then the dashboard deleted.
  await gadgetAction(page, 0, 'Remove');
  await page.getByRole('dialog').getByRole('button', { name: 'Remove' }).click();
  await expect(gadgets).toHaveCount(1);
  await page.getByRole('button', { name: 'Dashboard actions' }).click();
  await page.getByRole('menuitem', { name: 'Delete' }).click();
  const deleted = page.waitForResponse((r) => r.request().method() === 'DELETE' && /\/api\/v1\/dashboards\/[^/]+$/.test(r.url()));
  await page.getByRole('dialog').getByRole('button', { name: 'Delete' }).click();
  expect((await deleted).status()).toBe(204);
  await expect(page).toHaveURL(/\/dashboards$/);
  await expect(page.getByText(name)).toHaveCount(0);
  const id = url.split('/').pop();
  expect(await page.evaluate(async (id) => (await fetch(`/api/v1/dashboards/${id}`)).status, id)).toBe(404);
});

test('gadgets fed by a query count the tickets, as a chart and its table, and follow changes live', async ({ page }) => {
  test.setTimeout(120_000);
  const run = Date.now().toString(36).toUpperCase().slice(-5);
  const project = `QG${run}`;
  await signIn(page, adminEmail!, adminSecret!);
  await assignedTicket(page, project, `Count me ${run}`);
  const id = await newDashboard(page, `Counts ${run}`);
  await page.goto(`/dashboards/${id}`);
  await expect(page.getByText('No gadget yet')).toBeVisible();
  const dialog = page.getByRole('dialog');

  // A counter: an invalid query is refused in its settings, nothing saved.
  await page.getByRole('button', { name: 'Add a gadget' }).click();
  await dialog.getByRole('button', { name: /^Counter/ }).click();
  await expect(dialog.getByRole('heading', { name: 'Settings: Counter' })).toBeVisible();
  await dialog.getByLabel('Query').fill('project =');
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog.getByRole('alert')).toContainText('Character 10');
  await expect(page.locator('.gadget')).toHaveCount(0);
  await dialog.getByLabel('Query').fill(`project = ${project}`);
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toHaveCount(0);
  const counter = page.locator('app-counter-gadget a.value');
  await expect(counter).toHaveText('1');

  // A chart by status, its counts also as a table.
  await page.getByRole('button', { name: 'Add a gadget' }).click();
  await dialog.getByRole('button', { name: /^Chart/ }).click();
  await dialog.getByLabel('Query').fill(`project = ${project}`);
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toHaveCount(0);
  const chart = page.locator('app-chart-gadget');
  await expect(chart.locator('.bars .count')).toHaveText(['1']);
  await chart.getByRole('button', { name: 'Show as a table' }).click();
  await expect(chart.locator('tbody td')).toHaveText(['1']);
  expect(await accessibilityViolations(page)).toEqual([]);

  // A ticket created elsewhere: counted live, the page not reloaded.
  const navigations: string[] = [];
  page.on('framenavigated', (frame) => navigations.push(frame.url()));
  await anotherTicket(page, project, `Count me too ${run}`);
  await expect(counter).toHaveText('2', { timeout: 30_000 });
  await expect(chart.locator('tbody td')).toHaveText(['2']);
  expect(navigations).toEqual([]);

  expect(await deleteDashboard(page, id)).toBe(204);
});

test('a sprint burndown and a team workload mini-heatmap, as charts, tables and key figures', async ({ page }) => {
  test.setTimeout(120_000);
  const run = Date.now().toString(36).toUpperCase().slice(-5);
  const key = `AG${run}`;
  await signIn(page, adminEmail!, adminSecret!);
  const names = await agileAndTeam(page, key);
  const id = await newDashboard(page, `Delivery ${run}`);
  await page.goto(`/dashboards/${id}`);
  await expect(page.getByText('No gadget yet')).toBeVisible();
  const dialog = page.getByRole('dialog');

  // The burndown of the board's active sprint, then its days as a table.
  await page.getByRole('button', { name: 'Add a gadget' }).click();
  await dialog.getByRole('button', { name: /^Sprint burndown/ }).click();
  await expect(dialog.getByRole('heading', { name: 'Settings: Sprint burndown' })).toBeVisible();
  await dialog.getByRole('combobox', { name: 'Scrum board' }).click();
  await page.getByRole('option', { name: `${names.board} · ${names.project}` }).click();
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toHaveCount(0);
  const burndown = page.locator('app-burndown-gadget');
  await expect(burndown.locator('.sprint')).toHaveText(`${key} Sprint 1 · ${names.board}`);
  await expect(burndown.locator('ui-burndown-chart svg')).toBeVisible();
  await burndown.getByRole('button', { name: 'Show as a table' }).click();
  await expect(burndown.locator('ui-burndown-chart tbody tr')).toHaveCount(11);

  // The team's workload over four weeks from this one.
  await page.getByRole('button', { name: 'Add a gadget' }).click();
  await dialog.getByRole('button', { name: /^Team workload/ }).click();
  await dialog.getByRole('combobox', { name: 'Team' }).click();
  await page.getByRole('option', { name: names.team }).click();
  await expect(dialog.getByRole('combobox', { name: 'Weeks shown' })).toContainText('4 weeks');
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toHaveCount(0);
  const heatmap = page.locator('app-workload-heatmap-gadget');
  await expect(heatmap.locator('thead th')).toHaveCount(5);
  await expect(heatmap.locator('tbody th')).toHaveText([names.resource, 'Average']);
  await expect(heatmap.getByRole('link', { name: `Full heatmap of ${names.team}` })).toBeVisible();
  expect(await accessibilityViolations(page)).toEqual([]);

  // Made narrow, it shows this week's average and the overloads.
  const narrowed = saved(page);
  await gadgetAction(page, 1, 'Narrower');
  await narrowed;
  await expect(heatmap.locator('.figure .value')).toHaveText('0%');
  await expect(heatmap.locator('.figure .context')).toHaveText('No overload over the period');
  expect(await accessibilityViolations(page)).toEqual([]);

  // The burndown's "Detail" opens the board's reports.
  await burndown.getByRole('link', { name: `Detail: reports of ${names.board}` }).click();
  await expect(page).toHaveURL(/\/boards\/[^/]+\?view=reports$/);
  await expect(page.locator('.card-title').first()).toHaveText(`Burndown · ${key} Sprint 1`);

  expect(await deleteDashboard(page, id)).toBe(204);
});

test('a dashboard shared read only shows its viewer their own data, follows the owner live, and goes once revoked', async ({ browser }) => {
  test.skip(!viewerEmail || !viewerSecret, 'needs the viewer of the stack');
  test.setTimeout(180_000);
  const run = Date.now().toString(36).toUpperCase().slice(-5);
  const project = `SH${run}`;
  const name = `Shared cockpit ${run}`;
  const group = `Dashboard viewers ${run}`;
  const owner = await (await browser.newContext()).newPage();
  await signIn(owner, adminEmail!, adminSecret!);
  await assignedTicket(owner, project, `Shared ticket ${run}`);
  await groupOf(owner, group, viewerEmail!);
  const id = await newDashboard(owner, name);
  await owner.goto(`/dashboards/${id}`);
  const dialog = owner.getByRole('dialog');

  // A counter and a chart on the project the viewer does not see.
  for (const kind of ['Counter', 'Chart']) {
    await owner.getByRole('button', { name: 'Add a gadget' }).click();
    await dialog.getByRole('button', { name: new RegExp(`^${kind}`) }).click();
    await dialog.getByLabel('Query').fill(`project = ${project}`);
    await dialog.getByRole('button', { name: 'Save' }).click();
    await expect(dialog).toHaveCount(0);
  }
  await expect(owner.locator('app-counter-gadget a.value')).toHaveText('1');
  await expect(owner.locator('app-chart-gadget .bars .count')).toHaveText(['1']);

  // Shared with the group, read only, from the Share dialog.
  await owner.getByRole('button', { name: 'Share' }).click();
  await expect(dialog.getByRole('heading', { name: `Share “${name}”` })).toBeVisible();
  await expect(dialog.getByText('Not shared yet')).toBeVisible();
  await dialog.getByLabel('Share with').fill(group);
  await owner.getByRole('option', { name: group }).click();
  await expect(dialog.getByLabel('Role')).toContainText('Can view');
  await dialog.getByRole('button', { name: 'Share', exact: true }).click();
  await expect(dialog.locator('.share .name')).toHaveText([group]);
  expect(await accessibilityViolations(owner)).toEqual([]);
  await dialog.getByRole('button', { name: 'Close' }).click();
  await expect(owner.locator('.sharing')).toHaveText(`shared with ${group}`);

  // The viewer: no edit control, and only what they may see counted.
  const viewer = await (await browser.newContext()).newPage();
  await signIn(viewer, viewerEmail!, viewerSecret!);
  // One of their own, so the selector lists theirs and those shared with them apart.
  const own = await newDashboard(viewer, `Mine ${run}`);
  await viewer.goto(`/dashboards/${id}`);
  await expect(viewer.locator('.sharing')).toHaveText(`Dashboard of E2E Admin · read only · shared with ${group}`);
  await expect(viewer.locator('.gadget')).toHaveCount(2);
  await expect(viewer.locator('app-counter-gadget a.value')).toHaveText('0');
  await expect(viewer.locator('app-chart-gadget')).toContainText('No ticket matches.');
  await expect(viewer.getByRole('button', { name: 'Add a gadget' })).toHaveCount(0);
  await expect(viewer.getByRole('button', { name: 'Share' })).toHaveCount(0);
  await expect(viewer.locator('.gadget-menu')).toHaveCount(0);
  await viewer.getByRole('combobox', { name: 'Dashboard' }).click();
  await expect(viewer.getByRole('group', { name: 'Shared with me' }).getByRole('option', { name })).toBeVisible();
  await expect(viewer.getByRole('group', { name: 'My dashboards' }).getByRole('option', { name: `Mine ${run}` })).toBeVisible();
  await viewer.keyboard.press('Escape');
  expect(await accessibilityViolations(viewer)).toEqual([]);

  // The owner adds a gadget: the viewer sees it without reloading.
  const navigations: string[] = [];
  viewer.on('framenavigated', (frame) => navigations.push(frame.url()));
  await owner.getByRole('button', { name: 'Add a gadget' }).click();
  await dialog.getByRole('button', { name: /^My tickets/ }).click();
  await expect(owner.locator('.gadget')).toHaveCount(3);
  await expect(viewer.locator('.gadget')).toHaveCount(3, { timeout: 30_000 });

  // Revoked: no longer available to the viewer.
  await owner.getByRole('button', { name: 'Share' }).click();
  await dialog.getByRole('button', { name: `Stop sharing with ${group}` }).click();
  await expect(dialog.getByText('Not shared yet')).toBeVisible();
  await dialog.getByRole('button', { name: 'Close' }).click();
  await expect(viewer.getByText('This dashboard is no longer available')).toBeVisible({ timeout: 30_000 });
  expect(navigations).toEqual([]);

  expect(await deleteDashboard(owner, id)).toBe(204);
  expect(await deleteDashboard(viewer, own)).toBe(204);
});
