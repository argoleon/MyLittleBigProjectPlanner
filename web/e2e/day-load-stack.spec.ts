/**
 * The daily load on the production stack, nothing mocked (L08-US02): two
 * resources of 7 h a day, one with 50% on a ticket, the other with 4 h a
 * day on another ticket, over two weeks. The heatmap, by day and in its
 * table view, shows the load follow what the worker recomputes within
 * seconds: a capacity period with a 3.5 h Friday halves that Friday's load,
 * a leave empties its day, a holiday added to the calendar empties the day
 * of both resources, and removing the assignment from the ticket leaves
 * nothing planned.
 *
 * The resources use a site calendar of their own, without public holidays:
 * a holiday added to the organization calendar would change the load of
 * every resource of the tenant, those of the specs running alongside
 * included. Everything else is created for the run, so nothing is restored.
 *
 * Runs with `just compose-e2e` only: deploy/tests/e2e.sh creates the admin
 * and passes E2E_ADMIN_EMAIL and E2E_ADMIN_SECRET.
 */
import { type Locator, type Page, expect, test } from '@playwright/test';

import { accessibilityViolations } from './fixtures';

const adminEmail = process.env['E2E_ADMIN_EMAIL'];
const adminSecret = process.env['E2E_ADMIN_SECRET'];

test.skip(!adminEmail || !adminSecret, 'needs the compose stack (just compose-e2e)');

const DAY = 86_400_000;

/** As the date picker reads it in English. */
const typed = (time: number) => {
  const date = new Date(time);
  return `${date.getUTCMonth() + 1}/${date.getUTCDate()}/${date.getUTCFullYear()}`;
};

const iso = (time: number) => new Date(time).toISOString().slice(0, 10);

/** The Monday after today (UTC): the first of the two weeks planned. */
function nextMonday(): number {
  const now = new Date();
  const today = Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate());
  const weekday = (new Date(today).getUTCDay() + 6) % 7;
  return today + (7 - weekday) * DAY;
}

/**
 * Waits for a dialog to give the focus to its first field: filled before,
 * a field may lose its text to that late focus.
 */
async function opened(dialog: Locator): Promise<void> {
  await expect(dialog.locator(':focus')).toHaveCount(1);
}

interface Seeded {
  readonly team: string;
  readonly emma: string;
}

/**
 * Through the API, as the admin signed in on `page`: a site calendar
 * without public holidays, two people on it with 7 h a day, a team of
 * both, the project `key` with two stories; `emma` at 50% on the first and
 * `noah` 4 h a day on the second, from `from` to `to`.
 */
async function seed(
  page: Page,
  names: { key: string; site: string; team: string; emma: string; noah: string },
  from: string,
  to: string,
): Promise<Seeded> {
  return page.evaluate(
    async ({ names, from, to }) => {
      const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
      const headers = { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken };
      const call = async (path: string, method: string, body?: object, extra: Record<string, string> = {}) => {
        const response = await fetch(path, {
          method,
          headers: { ...headers, ...extra },
          body: body === undefined ? undefined : JSON.stringify(body),
        });
        if (response.status >= 300) throw new Error(`${method} ${path}: ${response.status} ${await response.text()}`);
        return response.status === 204 ? null : response.json();
      };
      const calendar = (await call('/api/v1/calendars', 'POST', {
        nameTranslations: { fr: names.site, en: names.site },
        holidaySet: 'none',
      })) as { id: string };
      const team = (await call('/api/v1/teams', 'POST', { nameTranslations: { fr: names.team, en: names.team } })) as { id: string };
      const ids: string[] = [];
      for (const displayName of [names.emma, names.noah]) {
        const resource = (await call('/api/v1/resources', 'POST', { kind: 'person', displayName, calendarId: calendar.id })) as {
          id: string;
        };
        // 7 h a day whatever the tenant's default.
        await call(`/api/v1/resources/${resource.id}/capacity-patterns`, 'POST', {
          effectiveFrom: '2000-01-03',
          minutes: [420, 420, 420, 420, 420, 0, 0],
        });
        await call(`/api/v1/teams/${team.id}/members/${resource.id}`, 'PUT');
        ids.push(resource.id);
      }
      await call('/api/v1/nodes', 'POST', { type: 'project', name: `Day load ${names.key}`, key: names.key });
      const form = (await (await fetch(`/api/v1/projects/${names.key}/issue-form`)).json()) as { types: { id: string; key: string }[] };
      const story = form.types.find((type) => type.key === 'story');
      for (const summary of ['Checkout page', 'Payment API']) {
        await call(`/api/v1/projects/${names.key}/issues`, 'POST', { summary, typeId: story?.id, priority: 'medium' }, { 'idempotency-key': crypto.randomUUID() });
      }
      await call(`/api/v1/issues/${names.key}-1/assignments`, 'POST', {
        resourceId: ids[0],
        segments: [{ start: from, end: to, mode: 'percentage', value: 50 }],
      });
      await call(`/api/v1/issues/${names.key}-2/assignments`, 'POST', {
        resourceId: ids[1],
        segments: [{ start: from, end: to, mode: 'hours_per_day', value: 240 }],
      });
      return { team: team.id, emma: ids[0] };
    },
    { names, from, to },
  );
}

/** The heatmap's table view, to which the Day scale is already chosen. */
async function showTable(page: Page): Promise<void> {
  await page.getByRole('radio', { name: 'Table' }).or(page.getByRole('button', { name: 'Table' })).first().click();
}

/**
 * Opens the cell of `name` in `column` (days from the Monday shown first)
 * of the table view; the side panel showing it.
 */
async function openCell(page: Page, name: string, column: number): Promise<Locator> {
  const row = page.locator('tr.mat-mdc-row', { hasText: name });
  await row.locator('td').nth(column).getByRole('button').click();
  const panel = page.locator('aside.panel');
  await expect(panel.locator('h2')).toHaveText(name);
  return panel;
}

/** A tile of the side panel: Capacity, Planned or Gap. */
const tile = (panel: Locator, label: string) => panel.locator('.tile').filter({ has: panel.page().getByText(label, { exact: true }) }).locator('dd');

/**
 * Until the worker has recomputed: opens the heatmap by day from `monday`
 * for the team, then the cell of `name` in `column`, and checks the side
 * panel and the table's cell with `check`, again and again for up to 30 s.
 * Both are checked on the same load of the page: the capacity is read live,
 * the load once recomputed, so a page read between the two would show the
 * new capacity with the former load.
 */
async function expectCell(
  page: Page,
  query: { monday: string; team: string },
  name: string,
  column: number,
  check: (panel: Locator, cell: Locator) => Promise<void>,
): Promise<void> {
  await expect(async () => {
    await page.goto(`/workload/heatmap?scale=day&date=${query.monday}&teamId=${query.team}`);
    await showTable(page);
    const panel = await openCell(page, name, column);
    await check(panel, page.locator('tr.mat-mdc-row', { hasText: name }).locator('td').nth(column));
  }).toPass({ timeout: 30_000 });
}

test('the daily load follows a capacity period, a leave, a holiday added and the assignment removed', async ({ page }) => {
  test.setTimeout(240_000);
  const stamp = Date.now();
  const key = `DL${String(stamp).slice(-6)}`;
  const emma = `E2E Emma ${stamp}`;
  const noah = `E2E Noah ${stamp}`;
  const site = `E2E Day load ${stamp}`;
  const team = `E2E Day load team ${stamp}`;
  const monday = nextMonday();
  // Columns of the heatmap by day, from that Monday.
  const firstThursday = 3;
  const firstFriday = 4;
  const secondTuesday = 8;
  const secondWednesday = 9;

  await page.context().addInitScript(() => localStorage.setItem('mlbpp.language', 'en'));
  await page.goto('/sign-in');
  await page.getByLabel('Email').fill(adminEmail!);
  await page.getByLabel('Password').fill(adminSecret!);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Home');
  const seeded = await seed(page, { key, site, team, emma, noah }, iso(monday), iso(monday + 11 * DAY));
  const query = { monday: iso(monday), team: seeded.team };

  // 1. Workload › Heatmap, the Day scale: the first Friday carries 3 h 30 min.
  await page.goto(`/workload/heatmap?date=${iso(monday)}&teamId=${seeded.team}`);
  await page
    .getByRole('radio', { name: 'Day', exact: true })
    .or(page.getByRole('button', { name: 'Day', exact: true }))
    .first()
    .click();
  await expect(page.getByRole('radio', { name: 'Day', exact: true })).toBeChecked();
  await expect(page.locator('.summary')).toContainText('Resources: 2 ·');
  await showTable(page);
  let panel = await openCell(page, emma, firstFriday);
  await expect(panel.locator('.eyebrow')).toContainText('Fri');
  await expect(tile(panel, 'Capacity')).toHaveText('7 h');
  await expect(tile(panel, 'Planned')).toHaveText('3 h 30 min');
  await expect(panel.locator('.issue-key')).toHaveText([`${key}-1`]);
  expect(await accessibilityViolations(page), 'heatmap by day with a cell open').toEqual([]);
  // The days the next steps change: 3 h 30 min for Emma, 4 h for Noah.
  panel = await openCell(page, emma, secondTuesday);
  await expect(tile(panel, 'Planned')).toHaveText('3 h 30 min');
  panel = await openCell(page, emma, secondWednesday);
  await expect(tile(panel, 'Planned')).toHaveText('3 h 30 min');
  panel = await openCell(page, noah, secondWednesday);
  await expect(tile(panel, 'Planned')).toHaveText('4 h');

  // 2. A new period from that Monday with a 3.5 h Friday: 1 h 45 min that Friday.
  await page.goto(`/workload/resources/${seeded.emma}`);
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(emma);
  const capacity = page.locator('app-capacity-card');
  await capacity.getByRole('button', { name: 'New period' }).click();
  let dialog = page.getByRole('dialog');
  await opened(dialog);
  await dialog.getByLabel('From').fill(typed(monday));
  await dialog.getByLabel('Friday').fill('3,5');
  await dialog.getByRole('button', { name: 'Add' }).click();
  await expect(capacity.getByRole('status')).toHaveText('The period was added.');
  await expectCell(page, query, emma, firstFriday, async (panel, cell) => {
    await expect(tile(panel, 'Capacity')).toHaveText('3 h 30 min', { timeout: 2_000 });
    await expect(tile(panel, 'Planned')).toHaveText('1 h 45 min', { timeout: 2_000 });
    await expect(cell).toContainText('50%, 1 h 45 min planned for 3 h 30 min available', { timeout: 2_000 });
  });

  // 3. A leave on the second Tuesday: nothing planned that day, the cell shows the absence.
  await page.goto(`/workload/resources/${seeded.emma}`);
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(emma);
  await page.getByRole('button', { name: 'Declare an absence' }).first().click();
  dialog = page.getByRole('dialog');
  await opened(dialog);
  await dialog.getByRole('combobox', { name: 'Kind' }).click();
  await page.getByRole('option', { name: 'Leave' }).click();
  await dialog.getByLabel('First day').fill(typed(monday + secondTuesday * DAY));
  await dialog.getByRole('button', { name: 'Declare' }).click();
  await expect(page.locator('app-absences-card').getByRole('status')).toHaveText('The absence was declared.');
  await expectCell(page, query, emma, secondTuesday, async (panel, cell) => {
    await expect(tile(panel, 'Planned')).toHaveText('0 h', { timeout: 2_000 });
    await expect(panel.locator('.items .empty')).toHaveText('Nothing planned in this period.', { timeout: 2_000 });
    await expect(cell).toHaveText('Awayaway the whole period', { timeout: 2_000 });
  });

  // 4. Workload › Calendars, the resources' calendar: a holiday added on the second Wednesday.
  await page.goto('/workload/calendars');
  await page.getByRole('link', { name: site }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(site);
  await page.getByRole('button', { name: 'Add an exception' }).click();
  dialog = page.getByRole('dialog');
  await opened(dialog);
  await dialog.getByLabel('Day', { exact: true }).fill(typed(monday + secondWednesday * DAY));
  await dialog.getByRole('radio', { name: 'Holiday added' }).or(dialog.getByRole('button', { name: 'Holiday added' })).first().click();
  await dialog.getByLabel('Name', { exact: true }).fill('Team day off');
  expect(await accessibilityViolations(page), 'exception dialog').toEqual([]);
  await dialog.getByRole('button', { name: 'Add' }).click();
  await expect(dialog).toHaveCount(0);
  await expect(page.getByRole('status')).toHaveText('The exception was added.');
  // Both resources carry 0 that day, the percentage and the hours per day alike.
  for (const name of [emma, noah]) {
    await expectCell(page, query, name, secondWednesday, async (panel, cell) => {
      await expect(tile(panel, 'Capacity')).toHaveText('0 h', { timeout: 2_000 });
      await expect(tile(panel, 'Planned')).toHaveText('0 h', { timeout: 2_000 });
      await expect(cell).toHaveText('–no working day', { timeout: 2_000 });
    });
  }

  // 5. Emma removed from the first story: her days show nothing planned, Noah's stay.
  await page.goto(`/issues/${key}-1`);
  const card = page.locator('app-issue-assignments');
  await card.getByRole('button', { name: `Remove ${emma} from the ticket` }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Remove' }).click();
  await expect(card.getByRole('status')).toHaveText(`${emma} was removed from the ticket.`);
  for (const column of [firstThursday, firstFriday]) {
    await expectCell(page, query, emma, column, async (panel, cell) => {
      await expect(tile(panel, 'Planned')).toHaveText('0 h', { timeout: 2_000 });
      await expect(panel.locator('.items .empty')).toHaveText('Nothing planned in this period.', { timeout: 2_000 });
      await expect(cell).toContainText('0 h planned for', { timeout: 2_000 });
    });
  }
  panel = await openCell(page, noah, firstThursday);
  await expect(tile(panel, 'Planned')).toHaveText('4 h');
});
