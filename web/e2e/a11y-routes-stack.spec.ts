/**
 * Every page of the internal application and the portal, swept by axe-core
 * (WCAG 2.1 A and AA) in light and dark modes, in French and English, on
 * the production stack, nothing mocked (L17-US04): behind nginx and its
 * Content-Security-Policy, filled with data created through the API.
 *
 * The pages are those of web/e2e/a11y-routes.json, which the unit tests
 * app.routes.spec.ts of the app and the portal keep in step with the
 * routers. Pages that need a token from an email (invitations, password
 * resets, magic links, tracking) are visited with an invalid one: the page
 * they then show is checked.
 *
 * Runs with `just compose-e2e` only: deploy/tests/e2e.sh creates the admin
 * and passes E2E_ADMIN_EMAIL and E2E_ADMIN_SECRET.
 */
import { type Page, expect } from '@playwright/test';

import sweep from './a11y-routes.json';
import { adminEmail, adminSecret, fill, test } from './a11y-seed';
import { accessibilityViolations } from './fixtures';

test.skip(!adminEmail || !adminSecret, 'needs the compose stack (just compose-e2e)');

/**
 * Waits for a page to have settled: its main heading shown, nothing loading
 * any more, no animation running (axe would read colors mid-fade).
 */
async function settled(page: Page): Promise<void> {
  await expect(page.getByRole('heading', { level: 1 }).first()).toBeVisible();
  await expect(page.locator('mat-progress-spinner, mat-spinner, [aria-busy="true"]')).toHaveCount(0);
  await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== 'running'));
}

const pages = [
  ...sweep.app.map((entry) => ({ ...entry, label: `app /${entry.path}` })),
  ...sweep.portal.map((entry) => ({ ...entry, label: `portal /${entry.path}` })),
];

for (const theme of ['light', 'dark'] as const) {
  for (const language of ['fr', 'en'] as const) {
    test.describe(`every page, ${theme} mode, ${language}`, () => {
      for (const entry of pages) {
        test(`${entry.label} has no axe-core violation`, async ({ browser, seed }) => {
          const context = await browser.newContext(entry.as === 'admin' ? { storageState: seed.storageState } : {});
          await context.addInitScript(
            ([language, theme]) => {
              localStorage.setItem('mlbpp.language', language);
              localStorage.setItem('mlbpp.theme', theme);
            },
            [language, theme] as const,
          );
          const page = await context.newPage();
          await page.goto(fill(entry.url, seed.values));
          await settled(page);
          await expect(page.locator('html')).toHaveAttribute('data-theme', theme);
          await expect(page.locator('html')).toHaveAttribute('lang', new RegExp(`^${language}`));
          expect(await accessibilityViolations(page)).toEqual([]);
          await context.close();
        });
      }
    });
  }
}

/**
 * What does not fit the page: how far it scrolls sideways, the elements out
 * of the screen (but in an area scrolled on its own) and the texts cut with
 * an ellipsis. Tables and the tabs' paginated header are exempt.
 */
async function overflow(page: Page) {
  return page.evaluate(() => {
    const width = document.documentElement.clientWidth;
    // Two-dimensional: a table, the tabs' paginated header; or not shown.
    const exempt = (element: Element): boolean =>
      element.closest('table, .mat-mdc-tab-header, .cdk-visually-hidden, [aria-hidden="true"]') !== null;
    // Scrolled on its own: what it holds may be wider than the screen.
    const scrolled = (element: Element): boolean => {
      for (let parent = element.parentElement; parent && parent !== document.body; parent = parent.parentElement) {
        if (['auto', 'scroll'].includes(getComputedStyle(parent).overflowX)) return true;
      }
      return false;
    };
    const describe = (element: Element) => `<${element.tagName.toLowerCase()} class="${element.className}"> "${element.textContent?.trim().slice(0, 40)}"`;
    const candidates = [...document.querySelectorAll<HTMLElement>('body *')].filter((element) => element.checkVisibility() && !exempt(element));
    // Out of the screen, or text cut with an ellipsis (even in an area scrolled on its own).
    const wider = candidates
      .filter((element) => element.getBoundingClientRect().right > width + 1 && !scrolled(element))
      .slice(0, 5)
      .map(describe);
    const cut = candidates
      .filter((element) => getComputedStyle(element).textOverflow === 'ellipsis' && element.scrollWidth > element.clientWidth + 1)
      .slice(0, 5)
      .map(describe);
    return { scroll: document.documentElement.scrollWidth - width, wider, cut };
  });
}

/**
 * RGAA 10.11 (WCAG 1.4.10): at 320 CSS pixels wide, the pages read in one
 * dimension need no horizontal scrolling. Tables, the board, the Gantt and
 * the heatmap are two-dimensional and exempt; the pages marked `reflow` in
 * a11y-routes.json are checked, in French (the longer words).
 */
test.describe('reflow at 320 px', () => {
  for (const entry of pages.filter((p) => 'reflow' in p && p.reflow)) {
    test(`${entry.label} needs no horizontal scrolling`, async ({ browser, seed }) => {
      const context = await browser.newContext({
        viewport: { width: 320, height: 640 },
        ...(entry.as === 'admin' ? { storageState: seed.storageState } : {}),
      });
      await context.addInitScript(() => localStorage.setItem('mlbpp.language', 'fr'));
      const page = await context.newPage();
      await page.goto(fill(entry.url, seed.values));
      await settled(page);
      expect(await overflow(page)).toEqual({ scroll: 0, wider: [], cut: [] });
      await context.close();
    });
  }
});

/**
 * RGAA 10.12 (WCAG 1.4.12): with the text spacing of the criterion, nothing
 * is cut or pushed out of the screen, on the same pages, in French.
 */
test.describe('text spacing', () => {
  for (const entry of pages.filter((p) => 'reflow' in p && p.reflow)) {
    test(`${entry.label} keeps its text whole with wider spacing`, async ({ browser, seed }) => {
      const context = await browser.newContext(entry.as === 'admin' ? { storageState: seed.storageState } : {});
      await context.addInitScript(() => localStorage.setItem('mlbpp.language', 'fr'));
      const page = await context.newPage();
      await page.goto(fill(entry.url, seed.values));
      await settled(page);
      await page.addStyleTag({
        content: `* { line-height: 1.5 !important; letter-spacing: 0.12em !important; word-spacing: 0.16em !important; }
          p { margin-bottom: 2em !important; }`,
      });
      expect(await overflow(page)).toEqual({ scroll: 0, wider: [], cut: [] });
      await context.close();
    });
  }
});
