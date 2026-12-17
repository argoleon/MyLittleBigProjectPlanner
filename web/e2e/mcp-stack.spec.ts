/**
 * An AI assistant at work through the MCP server, on the production stack,
 * nothing mocked (L16-US05): a client registers itself and the member
 * authorizes it by OAuth; through /mcp it lists the 12 tools, searches a
 * ticket, moves it to In progress and logs time on it, then is refused an
 * assignment that would overload a resource, with the day in excess. The
 * ticket's history shows the changes as made via MCP, and nothing was
 * assigned.
 *
 * Runs with `just compose-e2e` only: deploy/tests/e2e.sh creates the admin
 * and passes E2E_ADMIN_EMAIL and E2E_ADMIN_SECRET.
 */
import { createHash, randomBytes } from 'node:crypto';

import { type Page, expect, test } from '@playwright/test';

const adminEmail = process.env['E2E_ADMIN_EMAIL'];
const adminSecret = process.env['E2E_ADMIN_SECRET'];

test.skip(!adminEmail || !adminSecret, 'needs the compose stack (just compose-e2e)');

const REDIRECT = 'http://127.0.0.1:47614/callback';
const SCOPE = 'tickets:read tickets:write time:write workload:write';
const DAY = 86_400_000;

/** The tools of the specification (§16), as the server lists them. */
const TOOLS = [
  'search_tickets',
  'get_ticket',
  'list_options',
  'browse_hierarchy',
  'get_resource_load',
  'find_availability',
  'create_ticket',
  'update_ticket',
  'transition_ticket',
  'add_comment',
  'log_time',
  'assign_resource',
];

interface Answer {
  status: number;
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  body: any;
}

/** A request of the client, from its own page, which holds no session. */
async function call(
  client: Page,
  path: string,
  init: { method?: string; headers?: Record<string, string>; body?: string } = {},
): Promise<Answer> {
  return client.evaluate(
    async ({ path, init }) => {
      const response = await fetch(path, init);
      const text = await response.text();
      return { status: response.status, body: text ? JSON.parse(text) : null };
    },
    { path, init },
  );
}

/** A JSON-RPC request to the MCP server with the access token: its result. */
async function rpc(
  client: Page,
  token: string,
  method: string,
  params: object,
): Promise<Answer['body']> {
  const answer = await call(client, '/mcp', {
    method: 'POST',
    headers: {
      authorization: `Bearer ${token}`,
      accept: 'application/json, text/event-stream',
      'content-type': 'application/json',
      'mcp-protocol-version': '2025-06-18',
    },
    body: JSON.stringify({ jsonrpc: '2.0', id: 1, method, params }),
  });
  expect(answer.status, `${method}: ${JSON.stringify(answer.body)}`).toBe(200);
  expect(answer.body.error, `${method}: ${JSON.stringify(answer.body)}`).toBeUndefined();
  return answer.body.result;
}

/** The tool `name` called with `args`: whether it failed, and its answer. */
async function tool(
  client: Page,
  token: string,
  name: string,
  args: object,
): Promise<{ failed: boolean; answer: Answer['body'] }> {
  const result = await rpc(client, token, 'tools/call', { name, arguments: args });
  return { failed: result.isError === true, answer: JSON.parse(result.content[0].text) };
}

/** A Wednesday of next month that is never a public holiday, as in assignments-stack. */
function plainWednesday(): string {
  const now = new Date();
  const first = Date.UTC(now.getFullYear(), now.getMonth() + 1, 1);
  const weekday = (new Date(first).getUTCDay() + 6) % 7;
  let wednesday = first + ((2 - weekday + 7) % 7) * DAY;
  const date = new Date(wednesday);
  if (date.getUTCDate() === 1) wednesday += (date.getUTCMonth() === 4 ? 14 : 7) * DAY;
  return new Date(wednesday).toISOString().slice(0, 10);
}

/**
 * Through the API, as the admin signed in on `page`: blocking overloads
 * without tolerance, the project `key` with two stories, and the resource
 * `name` with 4 h on `day` through the second.
 */
async function seed(page: Page, key: string, name: string, day: string): Promise<void> {
  await page.evaluate(
    async ({ key, name, day }) => {
      const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
      const headers = { 'content-type': 'application/json', 'x-csrf-token': session.csrfToken };
      const call = async (
        path: string,
        method: string,
        body: object,
        extra: Record<string, string> = {},
      ) => {
        const response = await fetch(path, {
          method,
          headers: { ...headers, ...extra },
          body: JSON.stringify(body),
        });
        if (response.status >= 300)
          throw new Error(`${method} ${path}: ${response.status} ${await response.text()}`);
        return response.json();
      };
      const settings = (await (await fetch('/api/v1/tenant/workload-settings')).json()) as {
        defaultCapacityMinutes: number[];
      };
      await call(
        '/api/v1/tenant/workload-settings',
        'PUT',
        {
          defaultCapacityMinutes: settings.defaultCapacityMinutes,
          overloadTolerancePercent: 0,
          overloadMode: 'blocking',
        },
        { 'if-match': '*' },
      );
      await call('/api/v1/nodes', 'POST', { type: 'project', name: `MCP ${key}`, key });
      const form = (await (await fetch(`/api/v1/projects/${key}/issue-form`)).json()) as {
        types: { id: string; key: string }[];
      };
      const story = form.types.find((type) => type.key === 'story');
      for (const summary of ['Rotate the signing keys', 'Directory sync']) {
        await call(
          `/api/v1/projects/${key}/issues`,
          'POST',
          { summary, typeId: story?.id, priority: 'medium' },
          { 'idempotency-key': crypto.randomUUID() },
        );
      }
      const resource = (await call('/api/v1/resources', 'POST', {
        kind: 'generic',
        displayName: name,
      })) as { id: string };
      await call(`/api/v1/resources/${resource.id}/capacity-patterns`, 'POST', {
        effectiveFrom: '2000-01-03',
        minutes: [420, 420, 420, 420, 420, 0, 0],
      });
      await call(`/api/v1/issues/${key}-2/assignments`, 'POST', {
        resourceId: resource.id,
        segments: [{ start: day, end: day, mode: 'hours_per_day', value: 240 }],
      });
    },
    { key, name, day },
  );
}

test('an assistant searches, moves and logs time through MCP, and is refused an overload', async ({
  page,
  browser,
  baseURL,
}) => {
  test.setTimeout(120_000);
  const stamp = Date.now();
  const key = `MC${String(stamp).slice(-6)}`;
  const name = `E2E MCP ${stamp}`;
  const day = plainWednesday();
  const yesterday = new Date(stamp - DAY).toISOString().slice(0, 10);

  await page.context().addInitScript(() => localStorage.setItem('mlbpp.language', 'en'));
  await page.goto('/sign-in');
  await page.getByLabel('Email').fill(adminEmail!);
  await page.getByLabel('Password').fill(adminSecret!);
  await page.getByRole('button', { name: 'Sign in' }).click();
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Home');
  await seed(page, key, name, day);

  // The client registers itself; the member authorizes it.
  const client = await (await browser.newContext({ baseURL, ignoreHTTPSErrors: true })).newPage();
  await client.goto('/.well-known/oauth-authorization-server');
  const metadata = (await call(client, '/.well-known/oauth-authorization-server')).body;
  const resource = (await call(client, '/.well-known/oauth-protected-resource/mcp')).body;
  const registered = await call(client, '/api/oauth/register', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({
      client_name: 'E2E assistant',
      redirect_uris: [REDIRECT],
      token_endpoint_auth_method: 'none',
    }),
  });
  expect(registered.status, JSON.stringify(registered.body)).toBe(201);
  const clientId = registered.body.client_id as string;
  const verifier = randomBytes(32).toString('base64url');
  const authorize = new URL(metadata.authorization_endpoint);
  for (const [param, value] of Object.entries({
    response_type: 'code',
    client_id: clientId,
    redirect_uri: REDIRECT,
    scope: SCOPE,
    state: 'e2e-mcp',
    code_challenge: createHash('sha256').update(verifier).digest('base64url'),
    code_challenge_method: 'S256',
    resource: resource.resource,
  })) {
    authorize.searchParams.set(param, value);
  }
  let arrival: URL | undefined;
  await page.route(`${REDIRECT}**`, async (route) => {
    arrival = new URL(route.request().url());
    await route.fulfill({
      status: 200,
      contentType: 'text/plain',
      body: 'You can close this window.',
    });
  });
  await page.goto(authorize.pathname + authorize.search);
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(
    'E2E assistant asks for access to your account',
  );
  await page.getByRole('button', { name: 'Authorize' }).click();
  await expect.poll(() => arrival?.searchParams.get('code') ?? null).not.toBeNull();
  const exchanged = await call(client, '/api/oauth/token', {
    method: 'POST',
    headers: { 'content-type': 'application/x-www-form-urlencoded' },
    body: new URLSearchParams({
      grant_type: 'authorization_code',
      client_id: clientId,
      code: arrival!.searchParams.get('code')!,
      redirect_uri: REDIRECT,
      code_verifier: verifier,
    }).toString(),
  });
  expect(exchanged.status, JSON.stringify(exchanged.body)).toBe(200);
  const token = exchanged.body.access_token as string;

  // The server introduces itself and its 12 tools.
  const server = await rpc(client, token, 'initialize', {
    protocolVersion: '2025-06-18',
    capabilities: {},
    clientInfo: { name: 'e2e', version: '1' },
  });
  expect(server.instructions).toContain('permissions');
  const listed = await rpc(client, token, 'tools/list', {});
  expect(listed.tools.map((t: { name: string }) => t.name)).toEqual(TOOLS);

  // It finds the ticket, moves it and logs time on it.
  const found = await tool(client, token, 'search_tickets', {
    query: `project = ${key} AND summary ~ "signing"`,
  });
  expect(found.failed, JSON.stringify(found.answer)).toBe(false);
  expect(found.answer.tickets.map((t: { key: string }) => t.key)).toEqual([`${key}-1`]);
  const moved = await tool(client, token, 'transition_ticket', {
    key: `${key}-1`,
    to: 'in_progress',
  });
  expect(moved.failed, JSON.stringify(moved.answer)).toBe(false);
  expect(moved.answer.status).toBe('in_progress');
  const logged = await tool(client, token, 'log_time', {
    key: `${key}-1`,
    date: yesterday,
    duration: '1h30',
    comment: 'Keys rotated on staging',
  });
  expect(logged.failed, JSON.stringify(logged.answer)).toBe(false);
  expect(logged.answer.hours).toBe(1.5);

  // 4 h more on that Wednesday: 8 h for 7 h, refused with the day.
  const refused = await tool(client, token, 'assign_resource', {
    key: `${key}-1`,
    resource: name,
    segments: [{ start: day, end: day, hours_per_day: 4 }],
  });
  expect(refused.failed).toBe(true);
  expect(refused.answer.code).toBe('workload.overload');
  expect(refused.answer.days).toEqual([
    { date: day, planned_hours: 8, limit_hours: 7, capacity_hours: 7 },
  ]);

  // The history shows what the assistant did, via MCP; nothing was assigned.
  await page.goto(`/issues/${key}-1`);
  await page.getByRole('tab', { name: 'Activity' }).click();
  const timeLogged = page.locator('app-issue-activity .entry[data-action="time_logged"]');
  await expect(timeLogged.locator('.origin')).toHaveText(/via MCP/);
  const statusChanged = page.locator('app-issue-activity .entry', { hasText: 'In progress' });
  await expect(statusChanged.locator('.origin')).toHaveText(/via MCP/);
  const assignments = await page.evaluate(
    async (path) => (await (await fetch(path)).json()) as { items: unknown[] },
    `/api/v1/issues/${key}-1/assignments`,
  );
  expect(assignments.items).toEqual([]);
});
