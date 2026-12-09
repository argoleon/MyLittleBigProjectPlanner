/**
 * A portal's appearance and quotas, on the production stack, nothing mocked
 * (L13-US07): the admin picks a brand color, uploads a logo (scanned by
 * ClamAV and redrawn by the worker) and writes the welcome headline in the
 * Appearance tab; a visitor sees them on the portal, the whole page themed
 * from the brand color. Every brand color keeps the portal accessible (axe)
 * in light and dark. The portal's API answers carry its quota
 * (`RateLimit-*` headers).
 *
 * Runs with `just compose-e2e` only: deploy/tests/e2e.sh creates the admin
 * and passes E2E_ADMIN_EMAIL and E2E_ADMIN_SECRET.
 */
import { type Browser, type Page, expect, test } from '@playwright/test';

import { accessibilityViolations } from './fixtures';

const adminEmail = process.env['E2E_ADMIN_EMAIL'];
const adminSecret = process.env['E2E_ADMIN_SECRET'];

test.skip(!adminEmail || !adminSecret, 'needs the compose stack (just compose-e2e)');

/** A browser of its own, in English, light or dark. */
async function newPage(browser: Browser, colorScheme: 'light' | 'dark' = 'light'): Promise<Page> {
  const context = await browser.newContext({ colorScheme });
  await context.addInitScript(() => localStorage.setItem('mlbpp.language', 'en'));
  return context.newPage();
}

/**
 * A project and a published public portal on it, open to visitors without
 * an account, with one request type, through the API as the admin signed in on `admin`: the portal's id.
 */
async function publishedPortal(admin: Page, key: string, slug: string): Promise<string> {
  return admin.evaluate(
    async ({ key, slug }) => {
      const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
      const headers = { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken };
      const call = async (method: string, url: string, body: unknown, extra: Record<string, string> = {}) => {
        const response = await fetch(url, { method, headers: { ...headers, ...extra }, body: JSON.stringify(body) });
        if (!response.ok) throw new Error(`${method} ${url}: ${response.status} ${await response.text()}`);
        return response.json();
      };
      const project = await call('POST', '/api/v1/nodes', { type: 'project', name: `Project ${key}`, key });
      const portal = await call('POST', '/api/v1/portals', {
        name: `Help desk ${key}`,
        slug,
        projectId: project.id,
        visibility: 'public',
        anonymousEnabled: true,
      });
      const options = (await (await fetch(`/api/v1/portals/${portal.id}/request-type-options`)).json()) as {
        issueTypes: { id: string; offerable: boolean; fields: { fieldId?: string | null; requiredByConfiguration: boolean }[] }[];
      };
      const issueType = options.issueTypes.find((t) => t.offerable)!;
      const fields = [
        { builtin: 'summary', required: true },
        ...issueType.fields.filter((f) => f.fieldId && f.requiredByConfiguration).map((f) => ({ fieldId: f.fieldId, required: true })),
      ];
      await call('POST', `/api/v1/portals/${portal.id}/request-types`, {
        nameTranslations: { en: 'Report an incident', fr: 'Signaler un incident' },
        icon: 'report',
        issueTypeId: issueType.id,
        fields,
      });
      await call('PUT', `/api/v1/portals/${portal.id}/publication`, { published: true }, { 'if-match': '*' });
      return portal.id as string;
    },
    { key, slug },
  );
}

/** Sets the brand color of the portal `id` through the API, keeping the rest. */
async function brand(admin: Page, id: string, brandColor: string): Promise<void> {
  await admin.evaluate(
    async ({ id, brandColor }) => {
      const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
      const portal = await (await fetch(`/api/v1/portals/${id}`)).json();
      const response = await fetch(`/api/v1/portals/${id}/appearance`, {
        method: 'PUT',
        headers: { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken, 'if-match': '*' },
        body: JSON.stringify({ brandColor, welcomeTranslations: portal.welcomeTranslations, logoId: portal.logo?.id ?? null }),
      });
      if (!response.ok) throw new Error(`appearance: ${response.status} ${await response.text()}`);
    },
    { id, brandColor },
  );
}

/** A 600 × 200 PNG drawn by the browser: a logo wider than the portal's header takes. */
async function logoPng(page: Page): Promise<Buffer> {
  const dataUrl = await page.evaluate(() => {
    const canvas = document.createElement('canvas');
    canvas.width = 600;
    canvas.height = 200;
    const context = canvas.getContext('2d')!;
    context.fillStyle = '#0b6e4f';
    context.fillRect(0, 0, 600, 200);
    context.fillStyle = '#ffffff';
    context.font = 'bold 96px sans-serif';
    context.fillText('ACME', 60, 140);
    return canvas.toDataURL('image/png');
  });
  return Buffer.from(dataUrl.split(',')[1], 'base64');
}

/** The value of `--mat-sys-primary` the page's root uses. */
function primary(page: Page): Promise<string> {
  return page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue('--mat-sys-primary').trim());
}

test('a portal shows its brand color, logo and welcome text, accessible in light and dark', async ({ browser }) => {
  test.setTimeout(240_000);
  const run = Date.now().toString(36).toUpperCase().slice(-6);
  const key = `BR${run}`;
  const slug = `brand-${run.toLowerCase()}`;

  const admin = await newPage(browser);
  await admin.goto('/sign-in');
  await admin.getByLabel('Email').fill(adminEmail!);
  await admin.getByLabel('Password').fill(adminSecret!);
  await admin.getByRole('button', { name: 'Sign in' }).click();
  await expect(admin.getByRole('heading', { level: 1 })).toHaveText('Home');
  const portal = await publishedPortal(admin, key, slug);

  // Before: the product's theme, an icon, the portal's name.
  const visitor = await newPage(browser);
  await visitor.goto(`/portal/${slug}`);
  await expect(visitor.getByRole('heading', { level: 1 })).toHaveText(`Help desk ${key}`);
  const productPrimary = await primary(visitor);
  await expect(visitor.locator('header img')).toHaveCount(0);

  // The admin sets the appearance in its tab.
  await admin.goto(`/portals/${portal}/appearance`);
  // A single-choice toggle group: its toggles are radios.
  await expect(admin.getByRole('radio', { name: 'Default' })).toBeChecked();
  await admin.getByRole('radio', { name: 'Green' }).click();
  await expect(admin.getByRole('radio', { name: 'Green' })).toBeChecked();
  await admin.locator('input[type="file"]').setInputFiles({ name: 'logo.png', mimeType: 'image/png', buffer: await logoPng(admin) });
  await expect(admin.locator('.logo-notice')).toHaveText('The logo is ready. Save to show it on the portal.', { timeout: 90_000 });
  await expect(admin.locator('.logo-frame img')).toHaveJSProperty('naturalWidth', 384);
  await admin.getByRole('textbox', { name: 'Welcome text (English)' }).fill('How can we help?');
  await admin.getByRole('textbox', { name: 'Welcome text (French)' }).fill('Comment pouvons-nous vous aider ?');
  await expect(admin.locator('.sample[data-scheme="dark"] .sample-headline')).toHaveText('How can we help?');
  expect(await accessibilityViolations(admin), 'Appearance tab').toEqual([]);
  await admin.getByRole('button', { name: 'Save' }).click();
  await expect(admin.getByRole('status').filter({ hasText: 'saved' })).toHaveText('The portal’s appearance is saved.');

  // The visitor sees it: headline, logo, the page themed from green.
  await visitor.reload();
  await expect(visitor.getByRole('heading', { level: 1 })).toHaveText('How can we help?');
  const logo = visitor.getByRole('img', { name: `Logo of Help desk ${key}` });
  await expect(logo).toBeVisible();
  await expect(logo).toHaveJSProperty('naturalWidth', 384);
  await expect(logo).toHaveJSProperty('naturalHeight', 128);
  await expect.poll(() => primary(visitor)).not.toBe(productPrimary);
  expect(await accessibilityViolations(visitor), 'branded portal, light').toEqual([]);

  // Its API answers carry the portal's quota.
  const answer = await visitor.evaluate(async (slug) => {
    const response = await fetch(`/api/v1/portal/${slug}/branding`);
    return {
      status: response.status,
      limit: response.headers.get('ratelimit-limit'),
      remaining: response.headers.get('ratelimit-remaining'),
      brandColor: ((await response.json()) as { brandColor: string }).brandColor,
    };
  }, slug);
  expect(answer.status).toBe(200);
  expect(Number(answer.limit)).toBeGreaterThan(0);
  expect(Number(answer.remaining)).toBeGreaterThanOrEqual(0);
  expect(answer.brandColor).toBe('#0b6e4f');

  // Whatever the brand color, the portal stays accessible, light and dark.
  const dark = await newPage(browser, 'dark');
  for (const color of ['#0b6e4f', '#ffeb3b', '#b3261e', '#00ffff', '#111111']) {
    await brand(admin, portal, color);
    for (const [page, scheme] of [
      [visitor, 'light'],
      [dark, 'dark'],
    ] as const) {
      await page.goto(`/portal/${slug}`);
      await expect(page.getByRole('heading', { level: 1 })).toHaveText('How can we help?');
      await expect.poll(() => primary(page)).toMatch(/^light-dark\(/);
      expect(await accessibilityViolations(page), `${color}, ${scheme}`).toEqual([]);
    }
  }

  await dark.context().close();
  await visitor.context().close();
  await admin.context().close();
});
