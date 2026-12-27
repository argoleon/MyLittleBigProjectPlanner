/**
 * The key flows of the MVP done with the keyboard alone, on the production
 * stack (L17-US04, RGAA 4 themes 7, 10 and 12): signing in, creating a
 * ticket, moving a Kanban card, assigning a resource, reading the heatmap,
 * rescheduling on the Gantt and sending a portal request. After the page
 * is opened, nothing but keys: Tab reaches every control, and each element
 * that takes the focus on the way shows it (RGAA 10.7).
 *
 * Runs with `just compose-e2e` only, with the data of a11y-seed.ts.
 */
import { type Browser, type Locator, type Page, expect } from '@playwright/test';

import { type Seed, adminEmail, adminSecret, test } from './a11y-seed';

test.skip(!adminEmail || !adminSecret, 'needs the compose stack (just compose-e2e)');

/** A page in English, signed in as the admin unless `signedIn` is false. */
async function open(browser: Browser, seed: Seed, url: string, signedIn = true): Promise<Page> {
  const context = await browser.newContext(signedIn ? { storageState: seed.storageState } : {});
  await context.addInitScript(() => localStorage.setItem('mlbpp.language', 'en'));
  const page = await context.newPage();
  await page.goto(url);
  await expect(page.getByRole('heading', { level: 1 }).first()).toBeVisible();
  return page;
}

/**
 * Why the focused element shows no focus, or null when it does: an outline,
 * a box shadow, a bordered `::before`/`::after` (Material's strong focus
 * indicator, on the element or the `.mat-focus-indicator` of its control),
 * or the thicker outline of a focused form field.
 */
async function missingFocusIndicator(page: Page): Promise<string | null> {
  return page.evaluate(() => {
    const element = document.activeElement as HTMLElement | null;
    if (!element || element === document.body) return 'nothing has the focus';
    const drawn = (target: Element): boolean => {
      const style = getComputedStyle(target);
      if (style.outlineStyle !== 'none' && parseFloat(style.outlineWidth) >= 1) return true;
      if (style.boxShadow !== 'none') return true;
      return ['::before', '::after'].some((pseudo) => {
        const box = getComputedStyle(target, pseudo);
        return box.content !== 'none' && box.display !== 'none' && box.borderTopStyle !== 'none' && parseFloat(box.borderTopWidth) >= 1;
      });
    };
    if (drawn(element)) return null;
    if (element.closest('.mat-mdc-form-field.mat-focused')) return null;
    // A frame drawn around a composite control (`:focus-within`), such as the rich text editor's.
    for (let parent = element.parentElement, level = 0; parent && level < 4; parent = parent.parentElement, level++) {
      const style = getComputedStyle(parent);
      if (style.outlineStyle !== 'none' && parseFloat(style.outlineWidth) >= 1) return null;
    }
    // A checkbox, radio button or switch draws it on an element next to its input.
    const control = element.parentElement?.parentElement;
    if (control && [...control.querySelectorAll('.mat-focus-indicator')].some(drawn)) return null;
    const name = element.getAttribute('aria-label') ?? element.textContent?.trim().slice(0, 60) ?? '';
    return `<${element.tagName.toLowerCase()} class="${element.className}"> "${name}" shows no focus`;
  });
}

/**
 * Presses Tab until `target` (or an element inside it) has the focus; every
 * element on the way must show it. Past the last element, the focus leaves
 * the page once, as it goes to the browser, then starts again at the top.
 */
async function tabTo(page: Page, target: Locator, max = 80): Promise<void> {
  await expect(target).toBeVisible();
  for (let press = 1; press <= max; press++) {
    await page.keyboard.press('Tab');
    if ((await page.evaluate(() => document.activeElement === document.body)) && press < max) {
      await page.keyboard.press('Tab');
    }
    // Some controls draw it once their focus monitor has seen the focus: a moment later.
    await expect.poll(() => missingFocusIndicator(page), { message: `Tab ${press} toward ${target.toString()}`, timeout: 1_000 }).toBeNull();
    if (await target.evaluate((element) => element === document.activeElement || element.contains(document.activeElement))) return;
  }
  throw new Error(`${max} presses of Tab did not reach ${target.toString()}`);
}

test('signing in', async ({ browser, seed }) => {
  const page = await open(browser, seed, '/sign-in', false);
  await tabTo(page, page.getByLabel('Email'));
  await page.keyboard.type(adminEmail!);
  await tabTo(page, page.getByLabel('Password'));
  await page.keyboard.type(adminSecret!);
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Home');
});

test('creating a ticket from its project', async ({ browser, seed }) => {
  const page = await open(browser, seed, `/nodes/${seed.values['projectId']}`);
  await tabTo(page, page.getByRole('button', { name: 'New ticket' }));
  await page.keyboard.press('Enter');
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { name: 'New ticket' })).toBeVisible();
  await tabTo(page, dialog.getByLabel('Summary'));
  await page.keyboard.type('Announce the saved filters to screen readers');
  await tabTo(page, dialog.getByRole('button', { name: 'Create' }));
  await page.keyboard.press('Enter');
  await expect(dialog).toHaveCount(0);
  await expect(page.getByText('Announce the saved filters to screen readers')).toBeVisible();
});

test('moving a Kanban card to another column', async ({ browser, seed }) => {
  const key = seed.values['secondIssueKey'];
  const page = await open(browser, seed, `/boards/${seed.values['boardId']}`);
  const move = page.getByRole('button', { name: `Move ${key}` });
  await tabTo(page, move);
  await page.keyboard.press('Enter');
  const target = page.getByRole('menuitem').first();
  await expect(target).toBeFocused();
  const column = ((await target.textContent()) ?? '').trim().replace(/^Move to /, '');
  await page.keyboard.press('Enter');
  // Announced, the focus back on its menu in the new column.
  await expect(page.locator('.cdk-live-announcer-element')).toHaveText(`${key} moved to ${column}.`);
  await expect(move).toBeFocused();
  await expect(page.locator('.cell', { has: move })).toHaveAttribute('aria-label', new RegExp(column));
});

test('assigning a resource to a ticket', async ({ browser, seed }) => {
  const name = seed.values['resourceName'];
  const page = await open(browser, seed, `/issues/${seed.values['issueKey']}`);
  await tabTo(page, page.getByRole('button', { name: 'Add a resource' }));
  await page.keyboard.press('Enter');
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('combobox', { name: 'Resource' })).toBeVisible();
  await tabTo(page, dialog.getByRole('combobox', { name: 'Resource' }));
  await page.keyboard.type(name);
  await expect(page.getByRole('option', { name })).toBeVisible();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  await tabTo(page, dialog.getByLabel('Value 1'));
  await page.keyboard.press('ControlOrMeta+a');
  await page.keyboard.type('2');
  await tabTo(page, dialog.getByRole('button', { name: 'Save' }));
  await page.keyboard.press('Enter');
  await expect(dialog).toHaveCount(0);
  await expect(page.locator('app-issue-assignments article.assignment', { hasText: name })).toBeVisible();
});

test('reading the heatmap, then its table', async ({ browser, seed }) => {
  const page = await open(browser, seed, '/workload/heatmap');
  await tabTo(page, page.getByRole('application', { name: 'Resource workload' }));
  await page.keyboard.press('ArrowRight');
  await page.keyboard.press('Enter');
  const panel = page.locator('aside.panel');
  await expect(panel.locator('h2')).toBeVisible();
  await tabTo(page, page.getByRole('button', { name: 'Close the details' }));
  await page.keyboard.press('Enter');
  await expect(panel).toHaveCount(0);
  // The focus is back on the grid.
  await expect(page.getByRole('application', { name: 'Resource workload' })).toBeFocused();
  // The views are radio buttons: one tab stop, the arrows go from one to the other.
  await tabTo(page, page.getByRole('radio', { name: 'Heatmap' }));
  await page.keyboard.press('ArrowRight');
  await expect(page.getByRole('radio', { name: 'Table' })).toBeFocused();
  await page.keyboard.press('Space');
  await expect(page.getByRole('radio', { name: 'Table' })).toBeChecked();
  const cell = page.locator('button.cell-button').first();
  await tabTo(page, cell);
  await page.keyboard.press('Enter');
  await expect(panel.locator('h2')).toBeVisible();
});

test('rescheduling a ticket on the Gantt', async ({ browser, seed }) => {
  // The ticket nobody is assigned to: moving its dates asks nothing more.
  const key = seed.values['secondIssueKey'];
  const page = await open(browser, seed, `/gantt?q=${seed.values['projectQuery']}&scale=day`);
  const row = page.getByRole('grid', { name: 'Tickets of the Gantt' }).getByRole('row', { name: new RegExp(`^${key},`) });
  await tabTo(page, page.getByRole('grid', { name: 'Tickets of the Gantt' }));
  // In the grid, the arrows go from row to row. The focus follows at the next
  // render: pressed again before, the key would go past the row.
  for (let press = 0; press < 30 && !(await row.evaluate((element) => element === document.activeElement)); press++) {
    const from = await page.evaluate(() => document.activeElement?.getAttribute('data-index') ?? null);
    await page.keyboard.press('ArrowDown');
    await page.waitForFunction((index) => document.activeElement?.getAttribute('data-index') !== index, from);
  }
  await expect(row).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(page.locator('.announcement')).toContainText('Enter to save, Escape to cancel.');
  await page.keyboard.press('Enter');
  await expect(page.getByRole('status').filter({ hasText: `${key} rescheduled.` })).toBeAttached();
});

test('sending a request on a portal', async ({ browser, seed }) => {
  const page = await open(browser, seed, `/portal/${seed.values['portalSlug']}`);
  await tabTo(page, page.getByRole('link', { name: /Report a barrier/ }));
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { level: 1 })).toContainText('Report a barrier');
  await tabTo(page, page.getByRole('textbox', { name: 'Summary' }));
  await page.keyboard.type('The focus is lost after closing the menu');
  await tabTo(page, page.getByRole('button', { name: 'Send the request' }));
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { level: 1 })).toContainText('The focus is lost after closing the menu');
});
