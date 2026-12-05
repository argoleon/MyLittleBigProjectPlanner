/**
 * The multi-project Gantt on the production stack, nothing mocked
 * (L12-US02): the tenant admin builds a program of two projects with dated
 * tickets, one blocking another across the projects; the program's page
 * leads to its Gantt, which shows each project above its tickets beside
 * the timeline; the scale goes in the address, and the Gantt opens again
 * on the last query. A bar dragged with the mouse reschedules its ticket
 * (L12-US03): asked first, its assignment moves along, and the history
 * says so. A dependency drawn from a bar's handle onto another (L12-US04)
 * asks its lag, is listed when not met, refuses a cycle, and shows on the
 * ticket's links, where its lag is changed. With the keyboard alone
 * (L12-US05), a ticket is moved and saved, its dependencies changed in
 * their dialog; the table view flags a start date changed too early. A
 * second browser on the same Gantt (L12-US06) sees a bar moved and a
 * ticket created within seconds, and a move it previews while the ticket
 * changes is refused by its version and reported.
 *
 * Runs with `just compose-e2e` only: deploy/tests/e2e.sh creates the admin
 * and passes E2E_ADMIN_EMAIL and E2E_ADMIN_SECRET.
 */
import { type Page, expect, test } from '@playwright/test';

import { accessibilityViolations } from './fixtures';

const adminEmail = process.env['E2E_ADMIN_EMAIL'];
const adminSecret = process.env['E2E_ADMIN_SECRET'];

test.skip(!adminEmail || !adminSecret, 'needs the compose stack (just compose-e2e)');

async function signIn(page: Page, email: string, secret: string) {
  await page.context().addInitScript(() => localStorage.setItem('mlbpp.language', 'en'));
  await page.goto('/sign-in');
  await page.getByLabel('Email').fill(email);
  await page.getByLabel('Password').fill(secret);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Home');
}

/**
 * Through the API, as the admin signed in on `page`: the program `program`
 * with the projects `projects` under it, two dated tasks in each, the first
 * task of the first project blocking the second task of the second one.
 * The program's id.
 */
async function build(page: Page, program: string, projects: readonly string[]): Promise<string> {
  return page.evaluate(
    async ({ program, projects }) => {
      const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
      const headers = { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken };
      const post = async (path: string, body: object, extra: Record<string, string> = {}) => {
        const response = await fetch(path, { method: 'POST', headers: { ...headers, ...extra }, body: JSON.stringify(body) });
        if (response.status !== 201) throw new Error(`${path}: ${response.status} ${await response.text()}`);
        return (await response.json()) as { id: string; key: string };
      };
      const top = await post('/api/v1/nodes', { type: 'program', name: `Program ${program}`, key: program });
      for (const [n, key] of projects.entries()) {
        await post('/api/v1/nodes', { type: 'project', name: `Project ${key}`, key, parentId: top.id });
        const form = (await (await fetch(`/api/v1/projects/${key}/issue-form`)).json()) as { types: { id: string; key: string }[] };
        const task = form.types.find((type) => type.key === 'task');
        for (const [i, dates] of [
          ['2027-03-01', '2027-03-12'],
          ['2027-03-15', '2027-03-26'],
        ].entries()) {
          await post(
            `/api/v1/projects/${key}/issues`,
            { summary: `Step ${i + 1} of ${key}`, typeId: task?.id, startDate: dates[0], dueDate: dates[1] },
            { 'idempotency-key': crypto.randomUUID() },
          );
        }
        if (n === 1) await post(`/api/v1/issues/${projects[0]}-1/links`, { relation: 'blocks', issue: `${key}-2` });
      }
      return top.id;
    },
    { program, projects: [...projects] },
  );
}

test('a program’s Gantt shows each of its projects above its tickets, at the scale chosen', async ({ page }) => {
  test.setTimeout(120_000);
  // Unique per run: the stack keeps its data.
  const run = Date.now().toString(36).toUpperCase().slice(-5);
  const program = `PG-${run}`;
  const [first, second] = [`GA${run}`, `GB${run}`];
  await signIn(page, adminEmail!, adminSecret!);
  await page.goto('/');
  const id = await build(page, program, [first, second]);

  await page.goto(`/nodes/${id}`);
  await page.getByRole('link', { name: 'Program Gantt' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Gantt');
  await expect(page.getByRole('combobox', { name: 'Query' })).toHaveValue(`project IN descendantsOf("${program}") ORDER BY start`);
  await expect(page.getByRole('status').filter({ hasText: '2 projects · 4 tickets' })).toBeVisible();
  const table = page.getByRole('grid', { name: 'Tickets of the Gantt' });
  await expect(table.locator('.body [role="row"] .key')).toHaveText([first, `${first}-1`, `${first}-2`, second, `${second}-1`, `${second}-2`]);
  await expect(table.getByRole('row', { name: new RegExp(`^${second}-2,`) })).toContainText('Mar 15');
  await expect(page.getByRole('region', { name: 'Timeline' })).toBeVisible();
  expect(await accessibilityViolations(page)).toEqual([]);

  await page.getByRole('radio', { name: 'Month' }).click();
  await expect(page).toHaveURL(/scale=month/);
  await expect(page.getByRole('radio', { name: 'Month' })).toBeChecked();

  // The Gantt opens again on the last query.
  await page.getByRole('link', { name: 'Home' }).click();
  await page.getByRole('link', { name: 'Gantt' }).click();
  await expect(page.getByRole('combobox', { name: 'Query' })).toHaveValue(`project IN descendantsOf("${program}") ORDER BY start`);
  await expect(table.locator('.body [role="row"]')).toHaveCount(6);

  await table.getByRole('link', { name: `${first}-1` }).click();
  await expect(page).toHaveURL(new RegExp(`/issues/${first}-1$`));
});

/** Assigns a new generic resource `name` to `issue`, 1 to 5 March 2027, 2 h a day. */
async function assign(page: Page, issue: string, name: string): Promise<void> {
  await page.evaluate(
    async ({ issue, name }) => {
      const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
      const post = async (path: string, body: object) => {
        const headers = { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken, 'idempotency-key': crypto.randomUUID() };
        const response = await fetch(path, { method: 'POST', headers, body: JSON.stringify(body) });
        if (response.status !== 201) throw new Error(`${path}: ${response.status} ${await response.text()}`);
        return (await response.json()) as { id: string };
      };
      const resource = await post('/api/v1/resources', { kind: 'generic', displayName: name });
      await post(`/api/v1/issues/${issue}/assignments`, {
        resourceId: resource.id,
        segments: [{ start: '2027-03-01', end: '2027-03-05', mode: 'hours_per_day', value: 120 }],
        force: true,
      });
    },
    { issue, name },
  );
}

test('a bar dragged on the Gantt reschedules its ticket, its assignments along (L12-US03)', async ({ page }) => {
  test.setTimeout(120_000);
  const run = Date.now().toString(36).toUpperCase().slice(-5);
  const program = `PR-${run}`;
  const [first, second] = [`GC${run}`, `GD${run}`];
  const resource = `Planner ${run}`;
  await signIn(page, adminEmail!, adminSecret!);
  await page.goto('/');
  await build(page, program, [first, second]);
  await assign(page, `${first}-1`, resource);

  // At the day scale, the timeline opens on 1 March 2027 a third into the view.
  const query = `project IN descendantsOf("${program}") ORDER BY start`;
  await page.goto(`/gantt?q=${encodeURIComponent(query)}&scale=day`);
  const table = page.getByRole('grid', { name: 'Tickets of the Gantt' });
  const row = table.getByRole('row', { name: new RegExp(`^${first}-1,`) });
  await expect(row).toContainText('Mar 1');
  const timeline = page.getByRole('region', { name: 'Timeline' });
  await expect.poll(() => timeline.evaluate((element) => element.scrollLeft)).toBeGreaterThan(0);
  const box = (await timeline.boundingBox())!;
  const width = await timeline.evaluate((element) => element.clientWidth);
  // Its bar is the second row (under its project's summary), 32 px a day.
  const y = box.y + 48 + 36 + 18;
  const x = box.x + width / 3 + 2 * 32 + 16;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + 7 * 32, y, { steps: 10 });
  await page.mouse.up();

  // It has an assignment: asked whether it follows, shown how.
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { name: `Move ${first}-1` })).toBeVisible();
  await expect(dialog.getByRole('radio', { name: 'The dates and its assignments (1)' })).toBeChecked();
  await expect(dialog.getByRole('list', { name: 'Assignments moved' })).toContainText(`${resource}: Mar 1 – Mar 5 → Mar 8 – Mar 12`);
  expect(await accessibilityViolations(page)).toEqual([]);
  await dialog.getByRole('button', { name: 'Move' }).click();

  await expect(page.getByRole('status').filter({ hasText: `${first}-1 rescheduled with its assignments.` })).toBeAttached();
  await expect(row).toContainText('Mar 8');
  await expect(row).toContainText('Mar 19');
  const segments = await page.evaluate(async (issue) => {
    const list = (await (await fetch(`/api/v1/issues/${issue}/assignments`)).json()) as { items: { segments: { start: string; end: string }[] }[] };
    return list.items[0].segments;
  }, `${first}-1`);
  expect(segments).toEqual([expect.objectContaining({ start: '2027-03-08', end: '2027-03-12' })]);

  // The ticket's history says so.
  await page.goto(`/issues/${first}-1`);
  await page.getByRole('tab', { name: 'Activity' }).click();
  await expect(page.getByText('moved its assignments 7 days later (same weekdays)')).toBeVisible();
});

test('a dependency drawn on the Gantt has a lag, is flagged when not met, and never closes a cycle (L12-US04)', async ({ page }) => {
  test.setTimeout(120_000);
  const run = Date.now().toString(36).toUpperCase().slice(-5);
  const program = `PD-${run}`;
  const [first, second] = [`GE${run}`, `GF${run}`];
  await signIn(page, adminEmail!, adminSecret!);
  await page.goto('/');
  await build(page, program, [first, second]);

  // Wide enough for both bars at the day scale (32 px a day), where the
  // timeline opens on 1 March 2027 a third into the view.
  await page.setViewportSize({ width: 1600, height: 900 });
  const query = `project IN descendantsOf("${program}") ORDER BY start`;
  await page.goto(`/gantt?q=${encodeURIComponent(query)}&scale=day`);
  const table = page.getByRole('grid', { name: 'Tickets of the Gantt' });
  await expect(table.locator('.body [role="row"] .key')).toHaveText([first, `${first}-1`, `${first}-2`, second, `${second}-1`, `${second}-2`]);
  const timeline = page.getByRole('region', { name: 'Timeline' });
  await expect.poll(() => timeline.evaluate((element) => element.scrollLeft)).toBeGreaterThan(0);
  await expect(page.locator('section.violations')).toHaveCount(0);
  const box = (await timeline.boundingBox())!;
  const width = await timeline.evaluate((element) => element.clientWidth);
  const march1 = box.x + width / 3;
  const rowY = (index: number) => box.y + 48 + 36 * index + 18;

  // From the handle past the end of step 1 (row 1, 1–12 March) onto step 2
  // (row 2, 15–26 March), one working day of lag.
  await page.mouse.move(march1 + 12 * 32 + 9, rowY(1));
  await expect.poll(() => timeline.evaluate((element) => element.style.cursor)).toBe('crosshair');
  await page.mouse.down();
  await page.mouse.move(march1 + 15 * 32 + 16, rowY(2), { steps: 10 });
  await page.mouse.up();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { name: 'New dependency' })).toBeVisible();
  await expect(dialog).toContainText(`${first}-2 Step 2 of ${first} starts once ${first}-1 Step 1 of ${first} is finished, after the lag.`);
  expect(await accessibilityViolations(page)).toEqual([]);
  await dialog.getByRole('spinbutton', { name: 'Lag (working days)' }).fill('1');
  await dialog.getByRole('button', { name: 'Add' }).click();
  await expect(page.getByRole('status').filter({ hasText: `Dependency ${first}-1 → ${first}-2 added.` })).toBeAttached();

  // Step 2 may start on Tuesday 16 March at the earliest: flagged.
  const violations = page.locator('section.violations');
  await expect(violations.getByRole('heading')).toHaveText('warning 1 dependency not met');
  await expect(violations.getByRole('listitem')).toHaveText(
    `${first}-2 Step 2 of ${first} starts on Mar 15, before Mar 16: the earliest after ${first}-1 (lag +1).`,
  );
  expect(await accessibilityViolations(page)).toEqual([]);

  // Back from step 2 to step 1, from its page: a cycle, refused.
  await page.goto(`/issues/${first}-2`);
  const links = page.getByRole('region', { name: 'Sub-tasks and links' });
  await links.getByRole('button', { name: 'Link a ticket' }).click();
  await dialog.getByRole('combobox', { name: 'This ticket' }).click();
  await page.getByRole('option', { name: 'Blocks', exact: true }).click();
  await dialog.getByRole('combobox', { name: 'Ticket', exact: true }).fill(`${first}-1`);
  await page.getByRole('option', { name: new RegExp(`^${first}-1`) }).click();
  await dialog.getByRole('button', { name: 'Link', exact: true }).click();
  await expect(dialog.getByRole('alert')).toHaveText('This dependency would close a cycle: a ticket would end up waiting for itself.');
  await dialog.getByRole('button', { name: 'Cancel' }).click();

  // The ticket's links show the lag, changed there: the dependency is met.
  await page.goto(`/issues/${first}-1`);
  await expect(links.locator('.line', { hasText: `${first}-2` })).toContainText('Lag: +1 working day');
  await links.getByRole('button', { name: `Change the lag of the link with ${first}-2` }).click();
  await expect(dialog.getByRole('heading', { name: 'Change the lag' })).toBeVisible();
  await dialog.getByRole('spinbutton', { name: 'Lag (working days)' }).fill('0');
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(links.locator('.line', { hasText: `${first}-2` }).locator('.lag')).toHaveCount(0);
  await page.goto(`/gantt?q=${encodeURIComponent(query)}`);
  await expect(page.getByRole('grid', { name: 'Tickets of the Gantt' }).locator('.body [role="row"]')).toHaveCount(6);
  await expect(page.locator('section.violations')).toHaveCount(0);
});

test('the Gantt is used with the keyboard alone, and as a table (L12-US05)', async ({ page }) => {
  test.setTimeout(120_000);
  const run = Date.now().toString(36).toUpperCase().slice(-5);
  const program = `PK-${run}`;
  const [first, second] = [`GK${run}`, `GL${run}`];
  await signIn(page, adminEmail!, adminSecret!);
  await page.goto('/');
  await build(page, program, [first, second]);

  const query = `project IN descendantsOf("${program}") ORDER BY start`;
  await page.goto(`/gantt?q=${encodeURIComponent(query)}&scale=day`);
  const grid = page.getByRole('grid', { name: 'Tickets of the Gantt' });
  const rows = grid.locator('.body [role="row"]');
  await expect(rows).toHaveCount(6);
  const step1 = grid.getByRole('row', { name: new RegExp(`^${first}-1,`) });
  await expect(rows.nth(1)).toHaveAttribute(
    'aria-label',
    `${first}-1, Step 1 of ${first}, from Mar 1 to Mar 12, unassigned, ${second}-2 wait for it`,
  );

  // Step 1 two days later with the arrows: previewed, then saved on Enter.
  await rows.first().focus();
  await page.keyboard.press('ArrowDown');
  await expect(step1).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('ArrowRight');
  await expect(page.locator('.announcement')).toHaveText(`${first}-1 from Mar 3 to Mar 14: Enter to save, Escape to cancel.`);
  await page.keyboard.press('Enter');
  await expect(page.getByRole('status').filter({ hasText: `${first}-1 rescheduled.` })).toBeAttached();
  await expect(step1.locator('.date')).toHaveText(['Mar 3', 'Mar 14']);
  // Read again, its project now starts after the other one: below it, the focus following.
  await expect(rows.nth(4)).toHaveAttribute('aria-label', new RegExp(`^${first}-1,`));

  // Its dependencies: step 2 of the same project now waits for it; the other one no longer.
  await expect(step1).toBeFocused();
  await page.keyboard.press('d');
  const dialog = page.getByRole('dialog', { name: `Dependencies of ${first}-1` });
  await expect(dialog).toBeVisible();
  const waiting = dialog.getByRole('region', { name: 'Waited for by' });
  await expect(waiting).toContainText(`${second}-2`);
  expect(await accessibilityViolations(page)).toEqual([]);
  await dialog.getByRole('radio', { name: 'Is a successor' }).click();
  await dialog.getByRole('combobox', { name: 'Ticket of the Gantt' }).fill(`${first}-2`);
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  await dialog.getByRole('spinbutton', { name: 'Lag (working days)' }).fill('0');
  await page.keyboard.press('Enter');
  await expect(waiting.locator('.key')).toHaveText([`${second}-2`, `${first}-2`]);
  await dialog.getByRole('button', { name: `Remove the dependency with ${second}-2` }).click();
  await page.getByRole('dialog', { name: 'Remove this dependency?' }).getByRole('button', { name: 'Remove' }).click();
  await expect(waiting.locator('.key')).toHaveText([`${first}-2`]);
  await dialog.getByRole('button', { name: 'Close' }).click();
  await expect(dialog).toHaveCount(0);
  await expect(step1).toBeFocused();
  await expect(grid.getByRole('row', { name: new RegExp(`^${first}-2,`) })).toHaveAttribute(
    'aria-label',
    new RegExp(`waits for ${first}-1$`),
  );
  await expect(page.locator('section.violations')).toHaveCount(0);

  // As a table: step 2 starting before step 1 ends is flagged.
  await page.getByRole('radio', { name: 'Table' }).click();
  await expect(page).toHaveURL(/view=table/);
  const table = page.locator('app-gantt-table');
  const step2 = table.locator('tr', { hasText: `Step 2 of ${first}` });
  await expect(step2.locator('.predecessors')).toHaveText(`${first}-1`);
  expect(await accessibilityViolations(page)).toEqual([]);
  await table.getByRole('textbox', { name: `Start of ${first}-2` }).fill('3/10/2027');
  await page.keyboard.press('Tab');
  await expect(page.getByRole('status').filter({ hasText: `${first}-2 rescheduled.` })).toBeAttached();
  await expect(step2.locator('.violation')).toHaveText('warning Not met: earliest Mar 15, 2027');
  await expect(page.locator('section.violations')).toContainText(`${first}-2 Step 2 of ${first} starts on Mar 10, before Mar 15`);
});

/** Through the API, as the member signed in on `page`: `ticket` rescheduled to `start`–`due`, with its version. */
async function rescheduleThroughApi(page: Page, ticket: string, start: string, due: string): Promise<void> {
  await page.evaluate(
    async ({ ticket, start, due }) => {
      const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
      const read = (await (await fetch(`/api/v1/issues/${ticket}`)).json()) as { version: number };
      const response = await fetch(`/api/v1/issues/${ticket}/reschedule`, {
        method: 'POST',
        headers: { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken, 'if-match': `"${read.version}"` },
        body: JSON.stringify({ startDate: start, dueDate: due, shift: 'none', force: false }),
      });
      if (response.status !== 200) throw new Error(`${ticket}: ${response.status} ${await response.text()}`);
    },
    { ticket, start, due },
  );
}

test('a Gantt follows the changes made in another browser, and reports a move racing one (L12-US06)', async ({ page, browser }) => {
  test.setTimeout(120_000);
  const run = Date.now().toString(36).toUpperCase().slice(-5);
  const program = `PR-${run}`;
  const [first, second] = [`GR${run}`, `GS${run}`];
  await signIn(page, adminEmail!, adminSecret!);
  await page.goto('/');
  await build(page, program, [first, second]);
  const query = `/gantt?q=${encodeURIComponent(`project IN descendantsOf("${program}") ORDER BY start`)}&scale=day`;

  // A second browser on the same Gantt.
  const other = await browser.newContext();
  const elsewhere = await other.newPage();
  await signIn(elsewhere, adminEmail!, adminSecret!);
  await page.goto(query);
  await elsewhere.goto(query);
  const row = (on: Page, ticket: string) =>
    on.getByRole('grid', { name: 'Tickets of the Gantt' }).getByRole('row', { name: new RegExp(`^${ticket},`) });
  await expect(row(page, `${first}-1`).locator('.date')).toHaveText(['Mar 1', 'Mar 12']);
  await expect(row(elsewhere, `${first}-1`).locator('.date')).toHaveText(['Mar 1', 'Mar 12']);

  // Moved here with the keys: seen there within seconds, without reloading.
  await row(page, `${first}-1`).focus();
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('Enter');
  await expect(page.getByRole('status').filter({ hasText: `${first}-1 rescheduled.` })).toBeAttached();
  await expect(row(elsewhere, `${first}-1`).locator('.date')).toHaveText(['Mar 2', 'Mar 13'], { timeout: 10_000 });

  // A ticket of a project shown, created here: it appears there.
  await page.evaluate(async (project) => {
    const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
    const form = (await (await fetch(`/api/v1/projects/${project}/issue-form`)).json()) as { types: { id: string; key: string }[] };
    const response = await fetch(`/api/v1/projects/${project}/issues`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken, 'idempotency-key': crypto.randomUUID() },
      body: JSON.stringify({ summary: `Step 3 of ${project}`, typeId: form.types.find((t) => t.key === 'task')?.id, startDate: '2027-03-29', dueDate: '2027-04-09' }),
    });
    if (response.status !== 201) throw new Error(`${response.status} ${await response.text()}`);
  }, second);
  await expect(row(elsewhere, `${second}-3`)).toBeVisible({ timeout: 10_000 });
  expect(await accessibilityViolations(elsewhere)).toEqual([]);

  // There, a move previewed with the keys while it is changed here: the
  // change waits, Enter is refused by the version and says so.
  await row(elsewhere, `${second}-1`).focus();
  await elsewhere.keyboard.press('ArrowRight');
  await rescheduleThroughApi(page, `${second}-1`, '2027-03-08', '2027-03-19');
  await expect(row(elsewhere, `${second}-1`).locator('.date')).toHaveText(['Mar 1', 'Mar 12']);
  await elsewhere.keyboard.press('Enter');
  await expect(elsewhere.getByRole('status').filter({ hasText: `${second}-1 was changed by someone else meanwhile` })).toBeAttached();
  await expect(row(elsewhere, `${second}-1`).locator('.date')).toHaveText(['Mar 8', 'Mar 19']);
  await other.close();
});
