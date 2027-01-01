/**
 * The data the accessibility tests on the stack need (L17-US04), created
 * through the API by the tenant admin that deploy/tests/e2e.sh creates
 * (E2E_ADMIN_EMAIL, E2E_ADMIN_SECRET), once per run and shared by every
 * worker and spec: a11y-routes-stack.spec.ts and keyboard-stack.spec.ts.
 */
import { type Browser, type BrowserContext, test as base, expect } from '@playwright/test';
import { createHash, randomBytes } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';

export const adminEmail = process.env['E2E_ADMIN_EMAIL'];
export const adminSecret = process.env['E2E_ADMIN_SECRET'];

/** The admin's signed-in cookies, and the ids and keys of what was created. */
export interface Seed {
  storageState: Awaited<ReturnType<BrowserContext['storageState']>>;
  values: Record<string, string>;
}

/** Tests given the data (`seed`). */
export const test = base.extend<object, { seed: Seed }>({
  seed: [
    async ({ browser }, use) => {
      await use(await sharedSeed(browser));
    },
    { scope: 'worker', timeout: 180_000 },
  ],
});

/**
 * The data, created once per run of the stack's tests and shared by every
 * worker (a worker starts again after a failed test): the first one creates
 * it and writes it to a file named after the admin, whom
 * deploy/tests/e2e.sh creates anew each run; the others wait for that file.
 */
async function sharedSeed(browser: Browser): Promise<Seed> {
  const name = createHash('sha256').update(adminEmail!).digest('hex').slice(0, 16);
  const file = path.join('dist', 'e2e', `a11y-seed-${name}.json`);
  const lock = `${file}.lock`;
  fs.mkdirSync(path.dirname(file), { recursive: true });
  let owner = false;
  try {
    fs.closeSync(fs.openSync(lock, 'wx'));
    owner = true;
  } catch {
    // Another worker creates it.
  }
  if (owner && !fs.existsSync(file)) {
    try {
      const seed = await createSeed(browser);
      fs.writeFileSync(`${file}.tmp`, JSON.stringify(seed));
      fs.renameSync(`${file}.tmp`, file);
    } catch (error) {
      fs.rmSync(lock, { force: true });
      throw error;
    }
  }
  await expect.poll(() => fs.existsSync(file), { timeout: 150_000, message: 'the data of the sweep' }).toBe(true);
  return JSON.parse(fs.readFileSync(file, 'utf8')) as Seed;
}

/**
 * Signs the admin in, then creates through the API what the pages show: a
 * project with two tickets, a Kanban board, a dashboard, a resource, a team,
 * a site calendar, a recurring series, an export, a bulk action, a public
 * portal with a request type and a request, and an OAuth client to consent to.
 */
async function createSeed(browser: Browser): Promise<Seed> {
  const context = await browser.newContext();
  await context.addInitScript(() => localStorage.setItem('mlbpp.language', 'en'));
  const page = await context.newPage();
  await page.goto('/sign-in');
  await page.getByLabel('Email').fill(adminEmail!);
  await page.getByLabel('Password').fill(adminSecret!);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Home');

  const run = `${Date.now().toString(36)}${randomBytes(2).toString('hex')}`.toUpperCase().slice(-7);
  const values = await page.evaluate(async (run) => {
    const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
    const headers = { 'content-type': 'application/json', 'accept-language': 'en', 'x-csrf-token': session.csrfToken };
    const call = async <T>(method: string, url: string, body?: unknown, extra: Record<string, string> = {}): Promise<T> => {
      const response = await fetch(url, { method, headers: { ...headers, ...extra }, body: body === undefined ? undefined : JSON.stringify(body) });
      if (!response.ok) throw new Error(`${method} ${url}: ${response.status} ${await response.text()}`);
      return (response.status === 204 ? undefined : await response.json()) as T;
    };
    const get = <T>(url: string) => call<T>('GET', url);
    const today = new Date().toISOString().slice(0, 10);

    const key = `AX${run}`;
    const project = await call<{ id: string }>('POST', '/api/v1/nodes', { type: 'project', name: `Accessibility ${run}`, key });
    const form = await get<{ types: { id: string; key: string }[] }>(`/api/v1/projects/${key}/issue-form`);
    const task = form.types.find((type) => type.key === 'task') ?? form.types[0];
    const inDays = (days: number) => new Date(Date.now() + days * 86_400_000).toISOString().slice(0, 10);
    // Dated, so that the Gantt draws them.
    const issue = async (summary: string) =>
      call<{ id: string; key: string }>('POST', `/api/v1/projects/${key}/issues`, { summary, typeId: task.id, priority: 'medium', startDate: today, dueDate: inDays(7) }, {
        'idempotency-key': crypto.randomUUID(),
      });
    const first = await issue('Check the contrast of the reports');
    const second = await issue('Label the export buttons');

    const board = await call<{ id: string }>('POST', '/api/v1/boards', { nodeId: project.id, name: `Board ${run}`, kind: 'kanban', filter: `project = ${key}` });
    // Each worker creates its data: a member has few dashboards, so the first one is reused.
    const dashboards = await get<{ items: { id: string }[] }>('/api/v1/dashboards');
    const dashboard = dashboards.items[0] ?? (await call<{ id: string }>('POST', '/api/v1/dashboards', { name: `Dashboard ${run}` }));
    const resource = await call<{ id: string }>('POST', '/api/v1/resources', { kind: 'person', displayName: `Resource ${run}` });
    const team = await call<{ id: string }>('POST', '/api/v1/teams', { nameTranslations: { fr: `Équipe ${run}`, en: `Team ${run}` } });
    await call('PUT', `/api/v1/teams/${team.id}/members/${resource.id}`);
    const calendar = await call<{ id: string }>('POST', '/api/v1/calendars', { nameTranslations: { fr: `Site ${run}`, en: `Site ${run}` } });
    const series = await call<{ id: string }>('POST', `/api/v1/nodes/${project.id}/recurring-series`, {
      summary: 'Weekly accessibility review',
      typeId: task.id,
      frequency: 'daily',
      startsOn: today,
      count: 5,
      resourceIds: [resource.id],
      fixedTime: [{ start: '09:00', end: '10:00' }],
    });
    const exported = await call<{ id: string }>('POST', '/api/v1/exports', { query: `project = ${key}`, columns: ['key', 'summary', 'status'], format: 'csv', name: 'search' });
    const bulk = await call<{ id: string }>('POST', '/api/v1/bulk-actions', { selection: { issueIds: [second.id] }, action: { kind: 'modify', priority: 'high' } }, {
      'idempotency-key': crypto.randomUUID(),
    });
    // An import whose source the server may not reach: it stops at once, where
    // a source that does not answer is tried again for minutes (P01-US01).
    const connection = await call<{ id: string }>('POST', '/api/v1/import-connections', {
      system: 'jira',
      name: `Jira ${run}`,
      site: 'https://127.0.0.1',
      login: 'a11y@example.test',
      token: 'never-used',
    });
    const imported = await call<{ import: { id: string } }>('POST', '/api/v1/imports', {
      connectionId: connection.id,
      projects: [{ id: '1', key: 'A11Y', name: `Import ${run}` }],
    });
    for (let tries = 0; (await get<{ import: { failure: string | null } }>(`/api/v1/imports/${imported.import.id}`)).import.failure === null; tries++) {
      if (tries === 60) throw new Error('the import did not stop');
      await new Promise((resolve) => setTimeout(resolve, 500));
    }
    const configurations = await get<{ items: { id: string }[] } | { id: string }[]>('/api/v1/project-configs');
    const configuration = (Array.isArray(configurations) ? configurations : configurations.items)[0];

    // A public portal, open to requests without an account and to sign-ups.
    const slug = `a11y-${run.toLowerCase()}`;
    const portal = await call<{ id: string }>('POST', '/api/v1/portals', {
      name: `Help ${run}`,
      slug,
      projectId: project.id,
      visibility: 'public',
      anonymousEnabled: true,
      selfSignupEnabled: true,
    });
    const options = await get<{
      issueTypes: { id: string; offerable: boolean; fields: { fieldId?: string | null; requiredByConfiguration: boolean }[] }[];
    }>(`/api/v1/portals/${portal.id}/request-type-options`);
    const offered = options.issueTypes.find((type) => type.offerable)!;
    const requestType = await call<{ id: string }>('POST', `/api/v1/portals/${portal.id}/request-types`, {
      nameTranslations: { en: 'Report a barrier', fr: 'Signaler un obstacle' },
      descriptionTranslations: { en: 'Something you cannot reach or read.', fr: 'Un contenu inaccessible ou illisible.' },
      icon: 'report',
      issueTypeId: offered.id,
      fields: [
        { builtin: 'summary', required: true },
        { builtin: 'description', required: false },
        ...offered.fields.filter((f) => f.fieldId && f.requiredByConfiguration).map((f) => ({ fieldId: f.fieldId, required: true })),
      ],
    });
    await call('PUT', `/api/v1/portals/${portal.id}/publication`, { published: true }, { 'if-match': '*' });
    const request = await call<{ key: string }>('POST', `/api/v1/portal/${slug}/requests`, {
      requestTypeId: requestType.id,
      summary: 'The captcha has no audio alternative',
    });

    return {
      projectId: project.id,
      projectKey: key,
      projectName: `Accessibility ${run}`,
      secondIssueKey: second.key,
      resourceName: `Resource ${run}`,
      projectQuery: encodeURIComponent(`project = ${key}`),
      issueKey: first.key,
      boardId: board.id,
      dashboardId: dashboard.id,
      resourceId: resource.id,
      teamId: team.id,
      calendarId: calendar.id,
      seriesId: series.id,
      exportId: exported.id,
      bulkActionId: bulk.id,
      importId: imported.import.id,
      configurationId: configuration.id,
      portalId: portal.id,
      portalSlug: slug,
      requestTypeId: requestType.id,
      requestKey: request.key,
    };
  }, run);

  // An OAuth client the admin registers (dynamic registration is limited
  // per address): its consent page. From the browser, which reaches the
  // stack through Traefik.
  const redirect = 'http://127.0.0.1:8976/callback';
  const oauth = await page.evaluate(
    async ({ name, redirect }) => {
      const metadata = (await (await fetch('/.well-known/oauth-authorization-server')).json()) as { authorization_endpoint: string };
      const resource = (await (await fetch('/.well-known/oauth-protected-resource/mcp')).json()) as { resource: string };
      const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
      const response = await fetch('/api/v1/tenant/oauth-clients', {
        method: 'POST',
        headers: { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken },
        body: JSON.stringify({ name, kind: 'public', redirectUris: [redirect] }),
      });
      if (response.status !== 201) throw new Error(`POST /api/v1/tenant/oauth-clients: ${response.status} ${await response.text()}`);
      const created = (await response.json()) as { client: { clientId: string } };
      return { endpoint: metadata.authorization_endpoint, resource: resource.resource, clientId: created.client.clientId };
    },
    { name: `Accessibility client ${run}`, redirect },
  );
  expect(new URL(oauth.endpoint).pathname).toBe('/oauth/authorize');
  const challenge = createHash('sha256').update(randomBytes(32).toString('base64url')).digest('base64url');
  values['oauthQuery'] = new URLSearchParams({
    response_type: 'code',
    client_id: oauth.clientId,
    redirect_uri: redirect,
    scope: 'tickets:read',
    state: 'a11y',
    code_challenge: challenge,
    code_challenge_method: 'S256',
    resource: oauth.resource,
  }).toString();

  const storageState = await context.storageState();
  await context.close();
  return { storageState, values };
}

/** The URL of a page, its parameters filled from `values`. */
export function fill(url: string, values: Record<string, string>): string {
  return url.replace(/\{(\w+)\}/g, (_, name: string) => {
    const value = values[name];
    if (value === undefined) throw new Error(`no value for {${name}} in ${url}`);
    return value;
  });
}
