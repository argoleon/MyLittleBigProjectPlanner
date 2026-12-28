/**
 * The Gantt with the API mocked (L12, #348): a chart longer than the
 * screen stays as high as the screen allows, draws only the rows in view
 * and scrolls its table part and its timeline together.
 */
import type { Page } from '@playwright/test';

import { expect, test } from './fixtures';

const PROJECTS = 2;
const TICKETS = 150;

function addDays(iso: string, days: number): string {
  const date = new Date(`${iso}T00:00:00Z`);
  date.setUTCDate(date.getUTCDate() + days);
  return date.toISOString().slice(0, 10);
}

/** Two projects of 150 tickets each: 302 lines. */
function answer(): object {
  const type = { id: 't-task', key: 'task', label: 'Task', labelTranslations: { en: 'Task' }, icon: 'task_alt', color: 'task', isSubtask: false, isMilestone: false, parentIds: [] };
  const status = { id: 's-todo', key: 'todo', label: 'To do', category: 'todo' };
  const projects = [];
  const rows = [];
  for (let p = 0; p < PROJECTS; p++) {
    const key = `Q${p}`;
    for (let t = 0; t < TICKETS; t++) {
      const startDate = addDays('2027-01-04', t);
      rows.push({
        id: `i-${p}-${t}`,
        key: `${key}-${t + 1}`,
        summary: `Ticket ${t + 1} of ${key}`,
        projectId: `p-${p}`,
        type,
        status,
        assignee: null,
        startDate,
        dueDate: addDays(startDate, 3),
        progress: 0,
        milestone: false,
        version: 1,
        assignmentCount: 0,
      });
    }
    projects.push({ id: `p-${p}`, key, name: `Project ${key}`, start: '2027-01-04', end: addDays('2027-01-04', TICKETS + 2), progress: 0, canEdit: true });
  }
  return { projects, rows, dependencies: [], truncated: false, maxRows: 5_000 };
}

async function open(page: Page): Promise<void> {
  await page.route('**/api/v1/gantt', (route) => route.fulfill({ json: answer() }));
  await page.goto(`/gantt?q=${encodeURIComponent('project IN (Q0, Q1) ORDER BY start')}&scale=week`);
  await expect(page.locator('app-gantt-page .body [role="row"]').first()).toBeVisible();
}

const scrollTop = (page: Page, selector: string) => page.evaluate((s) => document.querySelector<HTMLElement>(s)!.scrollTop, selector);

test('a long Gantt stays within the screen, draws the rows in view and scrolls both parts together', async ({ page }) => {
  await open(page);
  const rows = page.locator('app-gantt-page .body [role="row"]');
  await expect(page.getByRole('grid')).toHaveAttribute('aria-rowcount', String(PROJECTS * (TICKETS + 1) + 1));

  // As high as the screen allows, not as high as its 302 lines.
  const chart = (await page.locator('app-gantt-page .chart').boundingBox())!;
  expect(chart.height).toBeLessThanOrEqual(page.viewportSize()!.height);
  expect(await rows.count()).toBeLessThan(100);

  // The timeline scrolled: the table part follows and draws the rows there.
  const rowHeight = await page.evaluate(() =>
    parseFloat(getComputedStyle(document.querySelector('app-gantt-page')!).getPropertyValue('--app-gantt-row-height')),
  );
  const top = 150 * rowHeight;
  await page.evaluate((y) => (document.querySelector<HTMLElement>('ui-gantt-timeline .scroller')!.scrollTop = y), top);
  await expect.poll(() => scrollTop(page, 'app-gantt-page .body')).toBe(top);
  await expect(page.locator('app-gantt-page .body [role="row"][data-index="155"]')).toBeVisible();
  expect(await rows.count()).toBeLessThan(100);

  // The table part scrolled with the wheel: the timeline follows.
  const body = (await page.locator('app-gantt-page .body').boundingBox())!;
  await page.mouse.move(body.x + body.width / 2, body.y + body.height / 2);
  await page.mouse.wheel(0, -40 * rowHeight);
  await expect.poll(() => scrollTop(page, 'ui-gantt-timeline .scroller')).toBeLessThan(top);
  expect(await scrollTop(page, 'ui-gantt-timeline .scroller')).toBe(await scrollTop(page, 'app-gantt-page .body'));
});

test("the query field's help stays above the dependencies not met", async ({ page }) => {
  // Ticket 1 of Q0 ends on Jan 7, ticket 2 starts on Jan 5.
  const dependency = { id: 'l-1', predecessorId: 'i-0-0', successorId: 'i-0-1', lagDays: 0, earliestStart: '2027-01-08', violated: true };
  await page.route('**/api/v1/gantt', (route) => route.fulfill({ json: { ...answer(), dependencies: [dependency] } }));
  await page.setViewportSize({ width: 1600, height: 900 });
  await page.goto(`/gantt?q=${encodeURIComponent('project IN (Q0, Q1) ORDER BY start')}&scale=week`);
  const violations = page.getByRole('region', { name: '1 dependency not met' });
  await expect(violations).toBeVisible();

  // At this width, the help takes two lines.
  const help = page.locator('app-query-editor mat-hint');
  const lineHeight = await help.evaluate((element) => parseFloat(getComputedStyle(element).lineHeight));
  const helpBox = (await help.boundingBox())!;
  expect(helpBox.height).toBeGreaterThan(1.5 * lineHeight);
  expect(helpBox.y + helpBox.height).toBeLessThanOrEqual((await violations.boundingBox())!.y);
});
