/**
 * Assignments in segments on the production stack, nothing mocked
 * (L08-US01, acceptance scenario L08-US01 of docs/en/acceptance/l08.md): on
 * a ticket spanning two working weeks, the admin assigns a resource 4 h a
 * day over the first week, then adds a total effort of 20 h over the
 * second, each time reading the dialog's load preview. A segment past the
 * ticket's due date and two segments on a same day are refused. A
 * part-time resource (3.5 h on Fridays) assigned at 50% shows 3 h 30 min a
 * day and 1 h 45 min on Fridays, and the card's planned total sums both
 * assignments.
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

/** A full-time week, Monday first: 7 h from Monday to Friday. */
const FULL_TIME = [420, 420, 420, 420, 420, 0, 0];
/** 7 h from Monday to Thursday, 3.5 h on Friday. */
const SHORT_FRIDAY = [420, 420, 420, 420, 210, 0, 0];

/** As the date picker reads it in English. */
const typed = (time: number) => {
  const date = new Date(time);
  return `${date.getUTCMonth() + 1}/${date.getUTCDate()}/${date.getUTCFullYear()}`;
};

/** A local date as the card shows it in English (`Feb 1`, `Feb 5, 2027`). */
const shown = (time: number, year = false) =>
  new Intl.DateTimeFormat('en-US', { day: 'numeric', month: 'short', ...(year ? { year: 'numeric' } : {}), timeZone: 'UTC' }).format(time);

/** The Monday at least six weeks from now, in UTC. */
function laterMonday(): number {
  const now = new Date();
  const today = Date.UTC(now.getFullYear(), now.getMonth(), now.getDate());
  const weekday = (new Date(today).getUTCDay() + 6) % 7;
  return today + (42 - weekday + 7) * DAY;
}

async function opened(dialog: Locator): Promise<void> {
  await expect(dialog.locator(':focus')).toHaveCount(1);
}

interface Seeded {
  /** Monday of the first week: the ticket's start. */
  readonly monday: number;
}

/**
 * Through the API, as the admin signed in on `page`: the resources `noah`
 * (7 h a day) and `emma` (3.5 h on Friday), the first Monday from
 * `candidate` on whose two weeks both work every weekday at their capacity
 * (no public holiday, no exception), and the project `key` with one story
 * from that Monday to the Friday after.
 */
async function seed(page: Page, key: string, noah: string, emma: string): Promise<Seeded> {
  const monday = await page.evaluate(
    async ({ key, noah, emma, candidate, fullTime, shortFriday }) => {
      const DAY = 86_400_000;
      const iso = (time: number) => new Date(time).toISOString().slice(0, 10);
      const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
      const headers = { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken };
      const call = async (path: string, method: string, body: object, extra: Record<string, string> = {}) => {
        const response = await fetch(path, { method, headers: { ...headers, ...extra }, body: JSON.stringify(body) });
        if (response.status >= 300) throw new Error(`${method} ${path}: ${response.status} ${await response.text()}`);
        return response.json();
      };
      const resources: [string, number[]][] = [];
      for (const [name, minutes] of [
        [noah, fullTime],
        [emma, shortFriday],
      ] as const) {
        const { id } = (await call('/api/v1/resources', 'POST', { kind: 'person', displayName: name })) as { id: string };
        await call(`/api/v1/resources/${id}/capacity-patterns`, 'POST', { effectiveFrom: '2000-01-03', minutes });
        resources.push([id, minutes]);
      }

      // Two weeks without a public holiday or exception for either resource.
      let monday = candidate;
      for (let tries = 0; ; tries++, monday += 7 * DAY) {
        if (tries === 20) throw new Error('no two plain working weeks in the next months');
        let plain = true;
        for (const [id, minutes] of resources) {
          const days = (await (await fetch(`/api/v1/resources/${id}/days?from=${iso(monday)}&to=${iso(monday + 11 * DAY)}`)).json()) as {
            minutes: number;
            absence?: unknown;
          }[];
          plain &&= days.length === 12 && days.every((day, i) => day.minutes === minutes[i % 7] && !day.absence);
        }
        if (plain) break;
      }

      await call('/api/v1/nodes', 'POST', { type: 'project', name: `Segments ${key}`, key });
      const form = (await (await fetch(`/api/v1/projects/${key}/issue-form`)).json()) as { types: { id: string; key: string }[] };
      const story = form.types.find((type) => type.key === 'story');
      await call(
        `/api/v1/projects/${key}/issues`,
        'POST',
        { summary: 'Customer portal sign-up', typeId: story?.id, priority: 'medium', startDate: iso(monday), dueDate: iso(monday + 11 * DAY) },
        { 'idempotency-key': crypto.randomUUID() },
      );
      return monday;
    },
    { key, noah, emma, candidate: laterMonday(), fullTime: FULL_TIME, shortFriday: SHORT_FRIDAY },
  );
  return { monday };
}

/** The cells of a row of the dialog's load preview: 0 capacity, 1 existing, 2 this assignment, 3 total. */
const previewRow = (dialog: Locator, row: number) => dialog.locator('.preview-table tbody tr').nth(row).locator('td');

/** A mode of a segment of the dialog, as a toggle button. */
const modeOf = (dialog: Locator, segment: number, mode: string) => {
  const group = dialog.getByLabel(`Mode of segment ${segment}`);
  return group.getByRole('radio', { name: mode }).or(group.getByRole('button', { name: mode })).first();
};

test('a resource is assigned in segments within the ticket’s dates, a part-time one by percentage', async ({ page }) => {
  test.setTimeout(150_000);
  const stamp = Date.now();
  const key = `SG${String(stamp).slice(-6)}`;
  const noah = `E2E Noah Carter ${stamp}`;
  const emma = `E2E Emma Hughes ${stamp}`;

  await page.context().addInitScript(() => localStorage.setItem('mlbpp.language', 'en'));
  await page.goto('/sign-in');
  await page.getByLabel('Email').fill(adminEmail!);
  await page.getByLabel('Password').fill(adminSecret!);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Home');
  const { monday } = await seed(page, key, noah, emma);
  const friday = monday + 4 * DAY;
  const secondMonday = monday + 7 * DAY;
  const due = monday + 11 * DAY;

  // 1-2. Noah Carter, 4 h a day over the first week.
  await page.goto(`/issues/${key}-1`);
  const card = page.locator('app-issue-assignments');
  await card.getByRole('button', { name: 'Add a resource' }).click();
  let dialog = page.getByRole('dialog');
  await opened(dialog);
  await expect(dialog.getByRole('heading', { name: 'Assign a resource' })).toBeVisible();
  await dialog.getByRole('combobox', { name: 'Resource' }).fill(noah);
  await page.getByRole('option', { name: noah }).click();
  // The period starts as the ticket's dates; h/day is the mode offered.
  await expect(dialog.getByLabel('Start of period 1')).toHaveValue(typed(monday));
  await expect(dialog.getByLabel('End of period 1')).toHaveValue(typed(due));
  await expect(modeOf(dialog, 1, 'h/day')).toHaveAttribute('aria-checked', 'true');
  await dialog.getByLabel('End of period 1').fill(typed(friday));
  await dialog.getByLabel('Value 1').fill('4');
  await expect(dialog.locator('.preview-title')).toHaveText(`Load preview of ${noah}`);
  await expect(previewRow(dialog, 0)).toHaveText(Array(5).fill('7 h'));
  await expect(previewRow(dialog, 2)).toHaveText(Array(5).fill('4 h'));
  await expect(previewRow(dialog, 3)).toHaveText(Array(5).fill('4 h'));
  expect(await accessibilityViolations(page), 'assignment dialog with its preview').toEqual([]);
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toHaveCount(0);
  await expect(card.getByRole('status')).toHaveText(`${noah} was assigned to the ticket.`);
  const noahBlock = card.locator('article.assignment', { hasText: noah });
  await expect(noahBlock.locator('table.segments tbody tr').first().locator('td')).toHaveText([
    `${shown(monday)} → ${shown(friday, true)}`,
    'Hours per day',
    '4 h/day',
    '20 h',
  ]);

  // 3. A second segment, 20 h of total effort over the second week.
  await noahBlock.getByRole('button', { name: `Edit ${noah}’s assignment` }).click();
  dialog = page.getByRole('dialog');
  await opened(dialog);
  await expect(dialog.getByRole('heading', { name: 'Edit the assignment' })).toBeVisible();
  await dialog.getByRole('button', { name: 'Add a segment' }).click();
  // It starts the day after the first one and ends on the ticket's due date.
  await expect(dialog.getByLabel('Start of period 2')).toHaveValue(typed(friday + DAY));
  await expect(dialog.getByLabel('End of period 2')).toHaveValue(typed(due));
  await dialog.getByLabel('Start of period 2').fill(typed(secondMonday));
  await modeOf(dialog, 2, 'Total effort').click();
  await dialog.getByLabel('Value 2').fill('20');
  // The 20 h spread over the 5 working days: 4 h each, as in the first week.
  await expect(previewRow(dialog, 2)).toHaveText(Array(10).fill('4 h'));
  await expect(previewRow(dialog, 1)).toHaveText(Array(10).fill('0 h'));
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toHaveCount(0);
  await expect(card.getByRole('status')).toHaveText(`${noah}’s assignment was saved.`);
  await expect(noahBlock.locator('table.segments tbody tr').nth(1).locator('td')).toHaveText([
    `${shown(secondMonday)} → ${shown(due, true)}`,
    'Total effort',
    '20 h over 5 working days',
    '20 h',
  ]);
  await expect(noahBlock.locator('.load')).toHaveText('40 h');

  // 4. Period 2 ending the day after the ticket's due date: refused.
  await noahBlock.getByRole('button', { name: `Edit ${noah}’s assignment` }).click();
  dialog = page.getByRole('dialog');
  await opened(dialog);
  await expect(dialog.getByLabel('End of period 2')).toHaveValue(typed(due));
  await dialog.getByLabel('End of period 2').fill(typed(due + DAY));
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog.locator('.message.error')).toHaveText('Segments must stay within the ticket’s dates.');
  await expect(dialog.locator('li.segment').nth(1).locator('mat-error')).toHaveText('Outside the ticket’s dates.');

  // 5. Back within the dates, but starting on the last day of period 1: refused.
  await dialog.getByLabel('End of period 2').fill(typed(due));
  await dialog.getByLabel('Start of period 2').fill(typed(friday));
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog.locator('.message.error')).toHaveText('Two segments of the assignment take a same day.');
  await expect(dialog.locator('li.segment').nth(1).locator('mat-error')).toHaveText(
    'Another segment of the assignment takes one of these days.',
  );
  await expect(dialog).toBeVisible();

  // 6. Cancelled: nothing changes. Emma Hughes at 50% over the whole ticket.
  await dialog.getByRole('button', { name: 'Cancel' }).click();
  await expect(dialog).toHaveCount(0);
  await expect(noahBlock.locator('table.segments tbody tr')).toHaveCount(2);
  await expect(noahBlock.locator('table.segments tbody tr').nth(1).locator('td').first()).toHaveText(
    `${shown(secondMonday)} → ${shown(due, true)}`,
  );
  await card.getByRole('button', { name: 'Add a resource' }).click();
  dialog = page.getByRole('dialog');
  await opened(dialog);
  await dialog.getByRole('combobox', { name: 'Resource' }).fill(emma);
  await page.getByRole('option', { name: emma }).click();
  await modeOf(dialog, 1, '%').click();
  await dialog.getByLabel('Value 1').fill('50');
  const week = (fullDay: string, friday: string) => [fullDay, fullDay, fullDay, fullDay, friday];
  await expect(previewRow(dialog, 0)).toHaveText([...week('7 h', '3 h 30 min'), ...week('7 h', '3 h 30 min')]);
  await expect(previewRow(dialog, 2)).toHaveText([...week('3 h 30 min', '1 h 45 min'), ...week('3 h 30 min', '1 h 45 min')]);
  await dialog.getByRole('button', { name: 'Save' }).click();
  await expect(dialog).toHaveCount(0);
  await expect(card.getByRole('status')).toHaveText(`${emma} was assigned to the ticket.`);

  // Both resources, by name, each with their segments; the planned total sums them: 40 h + 31 h 30 min.
  await expect(card.locator('article.assignment h3')).toHaveText([emma, noah]);
  const emmaBlock = card.locator('article.assignment', { hasText: emma });
  await expect(emmaBlock.locator('table.segments tbody tr').locator('td')).toHaveText([
    `${shown(monday)} → ${shown(due, true)}`,
    'Percentage',
    '50%',
    '31 h 30 min',
  ]);
  await expect(emmaBlock.locator('.load')).toHaveText('31 h 30 min');
  await expect(noahBlock.locator('table.segments tbody tr')).toHaveCount(2);
  await expect(card.locator('.subtitle')).toHaveText(`Planned total: 71 h 30 min · from ${shown(monday)} to ${shown(due)}`);
  expect(await accessibilityViolations(page), 'assignments card with two resources').toEqual([]);
});
