/**
 * The external sources of list fields (P02-US05): a tenant admin tries an
 * address, adds it and reads it again; sends the file of a CSV source; axe
 * on the tab and the dialog, in both themes and languages. The API is
 * mocked: there is no other system to read from on the stack. The reading
 * itself is covered by the integration tests `external_sources.rs`.
 */
import type { Page } from '@playwright/test';

import { SESSION, accessibilityViolations, expect, problem, test } from './fixtures';

const CUSTOMERS = {
  id: 's1',
  name: 'Customers',
  kind: 'json',
  url: 'https://erp.example/customers',
  itemsPath: 'data.items',
  keyField: 'id',
  labelField: 'name',
  frequency: 'daily',
  hasAuthorization: true,
  pending: false,
  syncedAt: '2027-01-05T09:00:00Z',
  skippedCount: 0,
  valueCount: 1280,
  obsoleteCount: 3,
  version: 1,
};

const SITES = {
  id: 's2',
  name: 'Sites',
  kind: 'csv',
  itemsPath: '',
  keyField: 'code',
  labelField: 'city',
  hasAuthorization: false,
  pending: false,
  syncedAt: '2027-01-04T09:00:00Z',
  failure: 'no_label',
  failingSince: '2027-01-05T09:00:00Z',
  skippedCount: 2,
  valueCount: 12,
  obsoleteCount: 0,
  version: 1,
};

/** The API as a tenant admin sees it; an address being read is done the next time it is asked for. */
async function mockSources(page: Page, items: object[]) {
  let sources = items as { id: string; pending: boolean }[];
  await page.route('**/api/v1/auth/session', (route) =>
    route.fulfill({ json: { ...SESSION, account: { ...SESSION.account, tenantRole: 'tenant_admin' } } }),
  );
  await page.route('**/api/v1/external-sources', (route) => {
    if (route.request().method() === 'POST') {
      const added = { ...CUSTOMERS, ...route.request().postDataJSON(), pending: true, syncedAt: null, valueCount: 0, obsoleteCount: 0 };
      delete added.authorization;
      sources = [...sources, added];
      return route.fulfill({ status: 201, json: added });
    }
    const shown = { items: sources };
    sources = sources.map((s) => (s.pending ? { ...s, pending: false, syncedAt: '2027-01-06T09:00:00Z', valueCount: 1280 } : s));
    return route.fulfill({ json: shown });
  });
  await page.route('**/api/v1/external-sources/test', (route) =>
    route.request().postDataJSON().url?.includes('wrong')
      ? route.fulfill(problem(502, 'external_source.unreadable', [{ field: 'url', code: 'not_found' }]))
      : route.fulfill({ json: { count: 1280, skipped: 0, values: [{ key: 'C-1', label: 'Acme' }, { key: 'C-2', label: 'Globex' }] } }),
  );
  await page.route('**/api/v1/external-sources/s2/file', (route) => route.fulfill({ json: { ...SITES, failure: undefined } }));
}

test('an admin tries an address, then adds it as a source', async ({ page }) => {
  await mockSources(page, []);
  await page.goto('/admin/sources');
  await expect(page.getByText('No source', { exact: true })).toBeVisible();
  await page.getByRole('button', { name: 'Add a source' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByLabel('Name', { exact: true }).fill('Clients');
  await dialog.getByLabel('Address', { exact: true }).fill('https://erp.example/wrong');
  await dialog.getByLabel('Where the list is').fill('data.items');
  await dialog.getByLabel('Key', { exact: true }).fill('id');
  await dialog.getByLabel('Label', { exact: true }).fill('name');
  await dialog.getByRole('button', { name: 'Test' }).click();
  await expect(dialog.getByRole('alert')).toHaveText('Nothing was found at this address.');

  await dialog.getByLabel('Address', { exact: true }).fill('https://erp.example/customers');
  await expect(dialog.getByRole('alert')).toHaveCount(0);
  await dialog.getByRole('button', { name: 'Test' }).click();
  await expect(dialog.getByText('Values read: 1,280')).toBeVisible();
  await expect(dialog.getByRole('listitem')).toHaveText(['C-1 Acme', 'C-2 Globex']);

  const created = page.waitForRequest((r) => r.method() === 'POST' && r.url().endsWith('/external-sources'));
  await dialog.getByRole('button', { name: 'Save' }).click();
  expect((await created).postDataJSON()).toEqual({
    name: 'Clients',
    kind: 'json',
    url: 'https://erp.example/customers',
    itemsPath: 'data.items',
    keyField: 'id',
    labelField: 'name',
    frequency: 'daily',
  });
  const row = page.getByRole('row', { name: /Clients/ });
  await expect(row).toContainText('Being read…');
  // Followed until the worker is done.
  await expect(row).toContainText('1,280', { timeout: 10_000 });
});

test('an admin sends the file of a CSV source', async ({ page }) => {
  await mockSources(page, [CUSTOMERS, SITES]);
  await page.goto('/admin/sources');
  const row = page.getByRole('row', { name: /Sites/ });
  await expect(row).toContainText('No line has this label');
  const chooser = page.waitForEvent('filechooser');
  await row.getByRole('button', { name: 'Send a file to “Sites”' }).click();
  const sent = page.waitForRequest((r) => r.method() === 'PUT' && r.url().endsWith('/s2/file'));
  await (await chooser).setFiles({ name: 'sites.csv', mimeType: 'text/csv', buffer: Buffer.from('code;city\n1;Orléans\n') });
  expect((await sent).postDataJSON()).toEqual({ content: 'code;city\n1;Orléans\n' });
  await expect(page.getByRole('status').filter({ hasText: 'The file of “Sites” is read' })).toBeVisible();
});

for (const [theme, language] of [['light', 'fr'], ['dark', 'en']] as const) {
  test.describe(`accessibility (${theme}, ${language})`, () => {
    test.use({ theme, language });

    test('the tab and the dialog pass axe and hold on a phone', async ({ page }) => {
      await mockSources(page, [CUSTOMERS, SITES]);
      await page.goto('/admin/sources');
      await expect(page.locator('app-sources-tab tr[mat-row]')).toHaveCount(2);
      expect(await accessibilityViolations(page), 'tab').toEqual([]);
      await page.setViewportSize({ width: 320, height: 640 });
      expect(await page.evaluate(() => document.documentElement.scrollWidth), 'tab at 320 px').toBeLessThanOrEqual(320);
      await page.setViewportSize({ width: 1280, height: 900 });
      await page.locator('app-sources-tab button.edit').first().click();
      await page.locator('app-source-dialog button.try').click();
      await expect(page.locator('app-source-dialog .sample li')).toHaveCount(2);
      expect(await accessibilityViolations(page), 'dialog').toEqual([]);
    });
  });
}
