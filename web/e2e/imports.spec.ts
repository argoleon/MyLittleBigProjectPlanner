/**
 * The import assistant (P01-US01), from a new connection to the report: a
 * tenant admin connects a Jira site, chooses a project, maps it, reads the
 * dry run and starts; axe on every step, in both themes and languages. The
 * API is mocked: there is no Jira site to read from on the stack. The
 * import itself is covered against a recorded Jira server by the
 * integration tests `imports.rs`.
 */
import type { Page } from '@playwright/test';

import { SESSION, accessibilityViolations, expect, test } from './fixtures';

const CONNECTION = {
  id: 'c1',
  system: 'jira',
  name: 'Support Jira',
  site: 'https://acme.example',
  login: 'ana@acme.example',
  createdAt: '2027-01-05T09:00:00Z',
  version: 1,
};

const IMPORT = {
  id: 'i1',
  system: 'jira',
  site: CONNECTION.site,
  connectionId: 'c1',
  requestedBy: 'Lucas Bernard',
  state: 'mapping',
  failure: null,
  canMap: true,
  doneCount: 0,
  totalCount: 1200,
  projects: [{ id: '10', key: 'SUP', name: 'Support', target: null, projectId: null as string | null }],
  createdAt: '2027-01-05T09:30:00Z',
  completedAt: null,
  version: 1,
};

const CATALOG = {
  types: [{ id: 't1', name: 'Task', isSubtask: false, statuses: [{ id: 's1', name: 'To Do', category: 'todo' }] }],
  fields: [{ id: 'f1', name: 'Customer', kind: 'text', canCreate: true, choices: [] }],
  priorities: ['Major'],
  people: [{ id: 'p1', name: 'Former Colleague', email: null }],
};

const PROPOSAL = {
  mapping: {
    types: { t1: { typeId: 'x1', statuses: { s1: 'd1' } } },
    fields: { f1: { action: 'create', fieldId: null } },
    priorities: { Major: 'high' },
    people: {},
  },
  startDateFields: [],
  types: [
    {
      id: 'x1',
      isSubtask: false,
      labelTranslations: { en: 'Task', fr: 'Tâche' },
      statuses: [{ id: 'd1', labelTranslations: { en: 'To do', fr: 'À faire' } }],
    },
  ],
  fields: [],
};

const REPORT = {
  created: 1180,
  skipped: 20,
  linked: 340,
  comments: 5400,
  timeEntries: 210,
  files: 75,
  filesLeft: 0,
  newFields: ['Customer'],
  findings: [
    { loss: 'subtask_without_parent', about: '', count: 20, examples: ['SUP-4'] },
    { loss: 'person_unknown', about: 'Former Colleague', count: 12, examples: ['SUP-1'] },
  ],
};

/** The API as a tenant admin sees it, its worker done as soon as it is read again. */
async function mockImports(page: Page) {
  let state = 'mapping';
  let reads = 0;
  let created = false;
  const detail = () => ({
    import: {
      ...IMPORT,
      state,
      canMap: state === 'mapping' || state === 'checked',
      projects: [{ ...IMPORT.projects[0], projectId: state === 'completed' ? 'n1' : null }],
    },
    configId: null,
    catalog: CATALOG,
    mapping: null,
    report: state === 'checked' || state === 'completed' ? REPORT : null,
  });
  const go = (next: string) => {
    state = next;
    reads = 0;
    return { json: detail() };
  };
  await page.route('**/api/v1/auth/session', (route) =>
    route.fulfill({ json: { ...SESSION, account: { ...SESSION.account, tenantRole: 'tenant_admin' } } }),
  );
  await page.route('**/api/v1/import-connections', (route) =>
    route.request().method() === 'POST' ? route.fulfill({ status: 201, json: CONNECTION }) : route.fulfill({ json: { items: [] } }),
  );
  await page.route('**/api/v1/import-connections/c1/projects', (route) =>
    route.fulfill({ json: { account: 'Ana Silva', items: [{ id: '10', key: 'SUP', name: 'Support' }] } }),
  );
  await page.route('**/api/v1/imports', (route) => {
    if (route.request().method() === 'GET') return route.fulfill({ json: { items: created ? [detail().import] : [] } });
    created = true;
    return route.fulfill({ status: 201, ...go('reading') });
  });
  await page.route('**/api/v1/imports/i1', (route) => {
    const done: Record<string, string> = { reading: 'mapping', checking: 'checked', writing: 'completed' };
    if (reads++ > 0 && done[state]) state = done[state];
    return route.fulfill({ json: detail() });
  });
  await page.route('**/api/v1/imports/i1/proposal', (route) => route.fulfill({ json: PROPOSAL }));
  await page.route('**/api/v1/imports/i1/mapping', (route) => route.fulfill({ json: detail() }));
  await page.route('**/api/v1/imports/i1/check', (route) => route.fulfill(go('checking')));
  await page.route('**/api/v1/imports/i1/start', (route) => route.fulfill(go('writing')));
  await page.route(/\/api\/v1\/project-configs(\?.*)?$/, (route) =>
    route.fulfill({
      json: { items: [{ id: 'k1', isDefault: true, name: 'Standard', nameTranslations: { en: 'Standard', fr: 'Standard' } }], nextCursor: null },
    }),
  );
  await page.route('**/api/v1/project-configs/k1/projects', (route) => route.fulfill({ json: { items: [] } }));
  await page.route(/\/api\/v1\/tenant\/members(\?.*)?$/, (route) =>
    route.fulfill({
      json: { items: [{ accountId: 'm1', displayName: 'Camille Petit', email: 'camille@acme.example', status: 'active' }], nextCursor: null },
    }),
  );
}

test('an admin imports a Jira project', async ({ page }) => {
  await mockImports(page);
  await page.goto('/admin/import');
  await expect(page.getByText('No import', { exact: true })).toBeVisible();
  await page.getByRole('link', { name: 'New import' }).click();

  await page.getByRole('button', { name: 'Add a connection' }).click();
  await page.getByLabel('Name').fill('Support Jira');
  await page.getByLabel('Address of the site').fill('https://acme.example');
  await page.getByLabel('Email of the Atlassian account').fill('ana@acme.example');
  await page.getByLabel('API token').fill('a-token');
  await page.getByRole('button', { name: 'Save and test' }).click();

  await expect(page.getByText('Support Jira: signed in as Ana Silva.')).toBeVisible();
  await page.getByRole('checkbox', { name: 'Support (SUP)' }).check();
  await page.getByRole('button', { name: 'Read the tickets' }).click();

  await expect(page).toHaveURL(/\/admin\/import\/i1$/);
  await expect(page.getByRole('heading', { name: 'Map the source to your organization' })).toBeVisible({ timeout: 10_000 });
  await page.getByLabel('Member for Former Colleague').fill('cam');
  await page.getByRole('option', { name: /Camille Petit/ }).click();
  await expect(page.getByLabel('Member for Former Colleague')).toHaveValue('Camille Petit');
  const saved = page.waitForRequest((r) => r.method() === 'PUT' && r.url().endsWith('/imports/i1/mapping'));
  await page.getByRole('button', { name: 'Save and check' }).click();
  expect((await saved).postDataJSON().mapping.people).toEqual({ p1: 'm1' });

  await expect(page.getByRole('heading', { name: 'What the import will do' })).toBeVisible({ timeout: 10_000 });
  await expect(page.getByText('1,180')).toBeVisible();
  await page.getByRole('button', { name: 'Start the import' }).click();
  await expect(page.getByRole('heading', { name: 'The import is complete' })).toBeVisible({ timeout: 10_000 });
  await expect(page.getByRole('link', { name: 'Support', exact: true })).toHaveAttribute('href', '/nodes/n1');
});

test('an admin connects OpenProject with a token only', async ({ page }) => {
  await mockImports(page);
  await page.goto('/admin/import/new');
  await page.getByRole('button', { name: 'Add a connection' }).click();
  await page.getByRole('combobox', { name: 'Tool' }).click();
  await page.getByRole('option', { name: 'OpenProject' }).click();
  await expect(page.getByLabel('Email of the Atlassian account')).toHaveCount(0);
  await page.getByLabel('Name').fill('Our OpenProject');
  await page.getByLabel('Address of the site').fill('https://op.example');
  await page.getByLabel('API token').fill('a-token');
  expect(await accessibilityViolations(page), 'connection').toEqual([]);
  const created = page.waitForRequest((r) => r.method() === 'POST' && r.url().endsWith('/import-connections'));
  await page.getByRole('button', { name: 'Save and test' }).click();
  expect((await created).postDataJSON()).toEqual({ system: 'openproject', name: 'Our OpenProject', site: 'https://op.example', token: 'a-token' });
  await expect(page.getByRole('checkbox', { name: 'Support (SUP)' })).toBeVisible();
});

for (const [theme, language] of [['light', 'fr'], ['dark', 'en']] as const) {
  test.describe(`accessibility (${theme}, ${language})`, () => {
    test.use({ theme, language });

    test('every step passes axe and holds on a phone', async ({ page }) => {
      await mockImports(page);
      const labels =
        language === 'fr'
          ? { check: 'Enregistrer et vérifier', start: 'Lancer l’import', checked: 'Ce que fera l’import', done: 'L’import est terminé' }
          : { check: 'Save and check', start: 'Start the import', checked: 'What the import will do', done: 'The import is complete' };
      await page.goto('/admin/import/new');
      await expect(page.locator('.connections')).toBeVisible();
      expect(await accessibilityViolations(page), 'source').toEqual([]);

      await page.goto('/admin/import/i1');
      const check = page.getByRole('button', { name: labels.check });
      await expect(check).toBeVisible();
      expect(await accessibilityViolations(page), 'mapping').toEqual([]);
      await page.setViewportSize({ width: 320, height: 640 });
      expect(await page.evaluate(() => document.documentElement.scrollWidth), 'mapping at 320 px').toBeLessThanOrEqual(320);
      await page.setViewportSize({ width: 1280, height: 720 });

      await check.click();
      await expect(page.locator('mat-progress-bar')).toBeVisible();
      expect(await accessibilityViolations(page), 'progress').toEqual([]);
      await expect(page.getByRole('heading', { name: labels.checked })).toBeVisible({ timeout: 10_000 });
      expect(await accessibilityViolations(page), 'dry run').toEqual([]);
      await page.getByRole('button', { name: labels.start }).click();
      await expect(page.getByRole('heading', { name: labels.done })).toBeVisible({ timeout: 10_000 });
      expect(await accessibilityViolations(page), 'report').toEqual([]);
    });
  });
}
