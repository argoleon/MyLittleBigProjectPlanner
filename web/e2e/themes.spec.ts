/**
 * Custom themes: made in the administration or in My account, chosen in the
 * theme menu, readable on real screens.
 */
import type { Page } from '@playwright/test';

import { accessibilityViolations, expect, test } from './fixtures';

/** The themes API, in memory. */
async function mockThemes(page: Page): Promise<void> {
  const lists: Record<string, object[]> = { themes: [], 'me/themes': [] };
  let choice: object = { kind: 'default' };
  let standard: object = { kind: 'standard' };
  for (const path of ['themes', 'me/themes']) {
    await page.route(`**/api/v1/${path}`, (route) => {
      if (route.request().method() === 'POST') {
        const theme = { id: `${lists[path].length}-${path.length}`, version: 1, ...route.request().postDataJSON() };
        lists[path].push(theme);
        return route.fulfill({ status: 201, json: theme });
      }
      const items = lists[path];
      return route.fulfill({ json: path === 'themes' ? { items, default: standard, limit: 50, canManage: true } : { items, choice, limit: 10 } });
    });
  }
  await page.route('**/api/v1/theme-default', (route) => {
    standard = route.request().postDataJSON();
    return route.fulfill({ json: standard });
  });
  await page.route('**/api/v1/me/theme-choice', (route) => {
    choice = route.request().postDataJSON();
    return route.fulfill({ json: choice });
  });
}

/** What My account asks besides the frame. */
async function mockAccount(page: Page): Promise<void> {
  await page.route('**/api/v1/account/mfa', (route) => route.fulfill({ json: { enabled: false, backupCodesLeft: 0, requiredByPolicy: false } }));
  for (const list of ['sessions', 'api-tokens', 'oauth-grants']) {
    await page.route(`**/api/v1/me/${list}`, (route) => route.fulfill({ json: [] }));
  }
}

const surface = (page: Page) => page.evaluate(() => getComputedStyle(document.body).backgroundColor);
const primary = (page: Page) => page.evaluate(() => document.documentElement.style.getPropertyValue('--mat-sys-primary'));

test.beforeEach(async ({ page }) => {
  await mockThemes(page);
  await mockAccount(page);
});

for (const theme of ['light', 'dark'] as const) {
  test.describe(`${theme} mode`, () => {
    test.use({ theme });

    test('an admin makes a theme and sets it as the default, seen at once and on the next page', async ({ page }) => {
      await page.goto('/admin/themes');
      await page.getByRole('button', { name: 'New theme' }).click();
      const editor = page.getByRole('dialog');
      // The dialog moves the focus to its first field once open.
      await expect(editor.getByLabel('Name')).toBeFocused();
      await editor.getByLabel('Name').fill('Forest');
      await editor.getByRole('textbox', { name: 'Main color', exact: true }).fill('#2e7d32');
      await editor.getByRole('textbox', { name: 'Accent (optional)', exact: true }).fill('#ff8f00');
      await editor.getByRole('radio', { name: 'Sharp' }).click();
      await animationsDone(page);
      expect(await accessibilityViolations(page)).toEqual([]);
      await editor.getByRole('button', { name: 'Save' }).click();
      await expect(page.getByRole('status')).toHaveText('Theme “Forest” saved.');
      expect(await primary(page)).toBe('');

      await page.getByRole('combobox', { name: 'Default theme' }).click();
      await page.getByRole('option', { name: 'Forest' }).click();
      await expect(page.locator('html')).toHaveAttribute('data-corners', 'sharp');
      expect(await primary(page)).toMatch(/^light-dark/);
      await expect(page.getByRole('listbox')).toHaveCount(0);
      await animationsDone(page);
      expect(await accessibilityViolations(page)).toEqual([]);

      await page.goto('/');
      await expect(page.locator('html')).toHaveAttribute('data-custom-theme', /:1$/);
      await expect(page.locator('main h1')).toBeVisible();
      await animationsDone(page);
      expect(await accessibilityViolations(page)).toEqual([]);
    });
  });
}

/** Colors are read once settled: a message fading in lacks contrast. */
async function animationsDone(page: Page) {
  await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== 'running'));
}

test('a member makes an advanced theme in My account; unreadable colors are refused', async ({ page }) => {
  await page.goto('/account');
  await page.getByRole('button', { name: 'New theme' }).click();
  const editor = page.getByRole('dialog');
  // The dialog moves the focus to its first field once open.
  await expect(editor.getByLabel('Name')).toBeFocused();
  await editor.getByLabel('Name').fill('Sand');
  await editor.getByRole('radio', { name: 'Advanced' }).click();
  const background = editor.getByRole('textbox', { name: 'Background', exact: true });
  await background.fill('#fff8e1');
  const text = editor.getByRole('textbox', { name: 'Text', exact: true });
  await text.fill('#bbbbbb');
  await expect(editor.getByText(/^Contrast of 1\.\d with “Background”/)).toBeVisible();
  await editor.getByRole('button', { name: 'Save' }).click();
  await expect(editor.getByRole('alert')).toHaveText('Fix the colors marked before saving.');
  await animationsDone(page);
  expect(await accessibilityViolations(page)).toEqual([]);
  await text.fill('#3e2723');
  await editor.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByRole('status')).toHaveText('Theme “Sand” created and applied.');

  const pick = async (name: string) => {
    await page.getByRole('button', { name: /^Theme:/ }).click();
    await page.getByRole('menuitemradio', { name, exact: true }).click();
  };
  await pick('Light');
  await expect.poll(() => surface(page)).toBe('rgb(255, 248, 225)');
  await expect(page.getByRole('menu')).toHaveCount(0);
  await animationsDone(page);
  expect(await accessibilityViolations(page)).toEqual([]);
  await pick('Standard');
  await expect.poll(() => surface(page)).not.toBe('rgb(255, 248, 225)');
  await pick('Sand');
  await expect.poll(() => surface(page)).toBe('rgb(255, 248, 225)');
  // Before the API answers, the page already has its colors.
  await page.route('**/api/v1/me/themes', () => new Promise(() => undefined));
  await page.reload();
  await expect.poll(() => surface(page)).toBe('rgb(255, 248, 225)');
});
