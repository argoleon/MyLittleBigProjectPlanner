/**
 * The administration of the platform (L18-US04): a super admin creates an
 * organization, invites its first admin, then deletes it by typing its name and sees it go; finds an
 * account and erases it; the others are not let in; axe on every page, in
 * both themes and languages. The API is mocked: the production stack of the
 * end-to-end tests runs in single-organization mode, where no other
 * organization can be created. The API itself is covered by the integration
 * tests `platform.rs`, `gdpr.rs` and `tenant_exports.rs`.
 */
import type { Page } from '@playwright/test';

import { SESSION, accessibilityViolations, expect, problem, test } from './fixtures';

interface Organization {
  id: string;
  slug: string;
  name: string;
  status: 'active' | 'deleting';
  version: number;
  [field: string]: unknown;
}

const organization = (id: string, slug: string, name: string): Organization => ({
  id,
  slug,
  url: `https://${slug}.planner.example`,
  name,
  defaultLocale: 'fr',
  timeZone: 'Europe/Paris',
  defaultCapacityMinutes: [420, 420, 420, 420, 420, 0, 0],
  overloadTolerancePercent: 0,
  overloadMode: 'blocking',
  storageQuotaBytes: null,
  apiRateLimitPerMinute: null,
  status: 'active',
  version: 1,
  createdAt: '2026-11-10T09:00:00Z',
  updatedAt: '2026-11-10T09:00:00Z',
});

const ACCOUNT = {
  id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7e01',
  email: 'camille.petit@acme.example',
  displayName: 'Camille Petit',
  platformAdmin: false,
  createdAt: '2026-11-10T09:00:00Z',
  tenants: [{ id: 'o1', slug: 'acme', name: 'Acme Industrie', accountType: 'internal', tenantRole: 'member', lastAdmin: false }],
};

/** The API as a platform super admin sees it: Acme, and what the test makes of it. */
async function mockPlatform(page: Page) {
  const organizations = [organization('o1', 'acme', 'Acme Industrie')];
  await page.route('**/api/v1/auth/session', (route) => route.fulfill({ json: { ...SESSION, platformAdmin: true } }));
  await page.route(/\/api\/v1\/platform\/tenants(\?.*)?$/, (route) => {
    if (route.request().method() === 'GET') {
      const items = organizations.map((o) => ({ ...o }));
      // The purge ends after the list was read once.
      const gone = organizations.findIndex((o) => o.status === 'deleting');
      if (gone >= 0) organizations.splice(gone, 1);
      return route.fulfill({ json: { items, nextCursor: null } });
    }
    const body = route.request().postDataJSON() as { slug: string; name: string };
    const created = { ...organization('o2', body.slug, body.name), ...body };
    organizations.push(created);
    return route.fulfill({ status: 201, json: created });
  });
  await page.route(/\/api\/v1\/platform\/tenants\/o\d(\?.*)?$/, (route) => {
    const url = new URL(route.request().url());
    const found = organizations.find((o) => url.pathname.endsWith(o.id));
    if (!found) return route.fulfill(problem(404, 'not_found'));
    if (route.request().method() === 'DELETE') {
      if (url.searchParams.get('confirm') !== found.slug) return route.fulfill(problem(400, 'tenant.confirmation_mismatch'));
      found.status = 'deleting';
      found.version++;
      return route.fulfill({ status: 202, json: found });
    }
    return route.fulfill({ json: found });
  });
  // Acme has its admin; a new organization has none until one is invited.
  let invited: string | null = null;
  await page.route('**/api/v1/platform/tenants/*/first-admin', (route) => {
    if (route.request().method() === 'POST') invited = (route.request().postDataJSON() as { email: string }).email;
    const invitation = invited ? { email: invited, status: 'pending', expiresAt: '2027-01-08T09:30:00Z' } : null;
    const hasAdmin = route.request().url().includes('/o1/');
    return route.fulfill({ json: { hasAdmin, invitation: hasAdmin ? null : invitation } });
  });
  await page.route('**/api/v1/platform/tenants/*/exports', (route) => route.fulfill({ json: { items: [] } }));
  await page.route('**/api/v1/platform/accounts/lookup', (route) => route.fulfill({ json: ACCOUNT }));
  await page.route('**/api/v1/platform/accounts/*/erasure', (route) => route.fulfill({ status: 204 }));
}

/** Lets the animations end before measuring contrast. */
async function animationsDone(page: Page) {
  await page.waitForFunction(() => document.getAnimations().every((a) => a.playState !== 'running'));
}

test('a super admin creates an organization, invites its first admin, then deletes it by typing its name', async ({ page }) => {
  await mockPlatform(page);
  await page.goto('/');
  await page.getByRole('link', { name: 'Platform', exact: true }).click();
  await expect(page).toHaveURL(/\/platform\/organizations$/);
  await expect(page.getByRole('link', { name: 'Acme Industrie' })).toBeVisible();

  await page.getByRole('link', { name: 'New organization' }).click();
  await page.getByLabel('Name', { exact: true }).fill('Globex Énergie');
  await expect(page.getByLabel('Identifier')).toHaveValue('globex-energie');
  await page.getByLabel('Storage for attachments').fill('20');
  await page.getByRole('button', { name: 'Create the organization' }).click();
  await expect(page).toHaveURL(/\/platform\/organizations\/o2$/);
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Globex Énergie');

  // Nobody manages it yet.
  await page.getByLabel('Email of the admin').fill('lucas.bernard@globex.example');
  await page.getByRole('button', { name: 'Send the invitation' }).click();
  await expect(page.getByText('The invitation was sent to lucas.bernard@globex.example.')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Send a new invitation' })).toBeVisible();

  await page.getByRole('button', { name: 'Delete the organization' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('textbox').fill('Globex');
  await dialog.getByRole('button', { name: 'Delete for good' }).click();
  await expect(dialog.getByText('This is not the name of the organization.')).toBeVisible();
  await dialog.getByRole('textbox').fill('Globex Énergie');
  await dialog.getByRole('button', { name: 'Delete for good' }).click();
  await expect(dialog).toBeHidden();
  await expect(page.getByText('Deletion in progress')).toBeVisible();

  // Listed as such until its data is gone.
  await page.getByRole('navigation', { name: 'Path' }).getByRole('link').click();
  const row = page.getByRole('row', { name: /Globex Énergie/ });
  await expect(row).toContainText('Deletion in progress');
  await expect(row).toHaveCount(0, { timeout: 15_000 });
  await expect(page.getByRole('link', { name: 'Acme Industrie' })).toBeVisible();
});

test('a super admin finds an account and erases it, after reading what is anonymized', async ({ page }) => {
  await mockPlatform(page);
  await page.goto('/platform/accounts');
  await page.getByLabel('Email of the account').fill(ACCOUNT.email);
  await page.getByRole('button', { name: 'Find' }).click();
  await expect(page.getByRole('heading', { name: 'Camille Petit' })).toBeVisible();
  await page.getByRole('button', { name: 'Erase the account' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toContainText('Deleted user #N');
  await dialog.getByRole('textbox').fill(ACCOUNT.email);
  await dialog.getByRole('button', { name: 'Erase for good' }).click();
  await expect(page.getByText('The account was erased.')).toBeVisible();
});

test('the others are not offered the platform, nor let in', async ({ page }) => {
  await page.goto('/platform/organizations');
  await expect(page).toHaveURL(/\/$/);
  await expect(page.getByRole('link', { name: 'Home', exact: true })).toBeVisible();
  await expect(page.getByRole('link', { name: 'Platform', exact: true })).toHaveCount(0);
});

for (const theme of ['light', 'dark'] as const) {
  for (const language of ['fr', 'en'] as const) {
    test.describe(`accessibility of the platform administration, ${theme} mode, ${language}`, () => {
      test.use({ theme, language });

      test('its pages and dialogs have no axe-core violation', async ({ page }) => {
        await mockPlatform(page);
        const check = async (what: string) => {
          await animationsDone(page);
          expect(await accessibilityViolations(page), what).toEqual([]);
        };
        await page.goto('/platform/organizations');
        await expect(page.locator('td .name')).toBeVisible();
        await check('organizations');

        await page.goto('/platform/organizations/new');
        await page.locator('button[type="submit"]').click();
        await expect(page.locator('mat-error').first()).toBeVisible();
        await check('new organization');

        await page.goto('/platform/organizations/o1');
        await expect(page.locator('app-export-tab ui-empty-state')).toBeVisible();
        await expect(page.locator('app-first-admin-card form')).toHaveCount(0);
        await check('organization');
        await page.route('**/api/v1/platform/tenants/o1/first-admin', (route) =>
          route.fulfill({ json: { hasAdmin: false, invitation: { email: ACCOUNT.email, status: 'expired', expiresAt: '2026-12-30T09:30:00Z' } } }),
        );
        await page.reload();
        await expect(page.locator('.invited.expired')).toBeVisible();
        await check('first admin');
        await page.locator('button.delete').click();
        await expect(page.getByRole('dialog')).toBeVisible();
        await check('deletion');

        await page.goto('/platform/accounts');
        await page.locator('input[type="email"]').fill(ACCOUNT.email);
        await page.locator('button.find').click();
        await expect(page.locator('.tenants li')).toBeVisible();
        await check('account');
        await page.locator('button.erase').click();
        await expect(page.getByRole('dialog')).toBeVisible();
        await check('erasure');
      });
    });
  }
}
