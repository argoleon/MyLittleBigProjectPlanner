/**
 * OAuth 2.1 on the production stack, nothing mocked (L15-US03): an MCP
 * client registers itself, sends a member to the consent page of the
 * organization, who signs in, sees what is asked and authorizes it; the
 * client exchanges the code with its PKCE verifier and calls the API in the
 * member's name. The member then revokes the access from My account, and
 * the access token stops working at once.
 *
 * Runs with `just compose-e2e` only: deploy/tests/e2e.sh creates the members
 * and passes E2E_VIEWER_EMAIL and E2E_VIEWER_SECRET.
 */
import { createHash, randomBytes } from 'node:crypto';

import { type Page, expect, test } from '@playwright/test';

import { accessibilityViolations } from './fixtures';

const email = process.env['E2E_VIEWER_EMAIL'];
const secret = process.env['E2E_VIEWER_SECRET'];

test.skip(!email || !secret, 'needs the compose stack (just compose-e2e)');

// A native client listening on the loopback: the browser's arrival there is caught.
const REDIRECT = 'http://127.0.0.1:47613/callback';

interface Answer {
  status: number;
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  body: any;
}

interface Call {
  method?: string;
  headers?: Record<string, string>;
  body?: string;
}

/**
 * A call of the client, from its own browser page: only Chromium reaches the
 * stack (E2E_HOST_RULES), and that page holds no session.
 */
async function call(client: Page, path: string, init: Call = {}): Promise<Answer> {
  return client.evaluate(
    async ({ path, init }) => {
      const response = await fetch(path, init);
      const text = await response.text();
      return { status: response.status, body: text ? JSON.parse(text) : null };
    },
    { path, init },
  );
}

/** A form body, as the token endpoint takes it. */
function form(params: Record<string, string>): Call {
  return {
    method: 'POST',
    headers: { 'content-type': 'application/x-www-form-urlencoded' },
    body: new URLSearchParams(params).toString(),
  };
}

test('an MCP client is authorized, calls the API, and loses access once revoked', async ({ page, browser, baseURL }) => {
  test.setTimeout(90_000);
  await page.context().addInitScript(() => localStorage.setItem('mlbpp.language', 'en'));
  const client = await (await browser.newContext({ baseURL, ignoreHTTPSErrors: true })).newPage();
  await client.goto('/.well-known/oauth-authorization-server');

  // Discovery, then registration without an admin.
  const metadata = (await call(client, '/.well-known/oauth-authorization-server')).body;
  expect(metadata.code_challenge_methods_supported).toEqual(['S256']);
  const resource = (await call(client, '/.well-known/oauth-protected-resource/mcp')).body;
  expect(resource.authorization_servers).toEqual([metadata.issuer]);
  const registered = await call(client, '/api/oauth/register', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ client_name: 'E2E MCP client', redirect_uris: [REDIRECT], token_endpoint_auth_method: 'none' }),
  });
  expect(registered.status, JSON.stringify(registered.body)).toBe(201);
  const clientId = registered.body.client_id as string;

  // The member goes to the consent page, signing in on the way.
  const verifier = randomBytes(32).toString('base64url');
  const challenge = createHash('sha256').update(verifier).digest('base64url');
  const authorize = new URL(metadata.authorization_endpoint);
  for (const [name, value] of Object.entries({
    response_type: 'code',
    client_id: clientId,
    redirect_uri: REDIRECT,
    scope: 'tickets:read',
    state: 'e2e-state',
    code_challenge: challenge,
    code_challenge_method: 'S256',
    resource: resource.resource,
  })) {
    authorize.searchParams.set(name, value);
  }
  await page.goto(authorize.pathname + authorize.search);
  await expect(page).toHaveURL(/\/sign-in\?returnUrl=/);
  await page.getByLabel('Email').fill(email!);
  await page.getByLabel('Password').fill(secret!);
  await page.getByRole('button', { name: 'Sign in' }).click();

  await expect(page.getByRole('heading', { level: 1 })).toHaveText('E2E MCP client asks for access to your account');
  await expect(page.getByText('You will then go back to 127.0.0.1.')).toBeVisible();
  await expect(page.getByText('Read tickets, search, boards, sprints and versions')).toBeVisible();
  expect(await accessibilityViolations(page), 'consent page').toEqual([]);

  // Authorized: the browser arrives at the client with the code.
  let arrival: URL | undefined;
  await page.route(`${REDIRECT}**`, async (route) => {
    arrival = new URL(route.request().url());
    await route.fulfill({ status: 200, contentType: 'text/plain', body: 'You can close this window.' });
  });
  await page.getByRole('button', { name: 'Authorize' }).click();
  await expect.poll(() => arrival?.searchParams.get('code') ?? null).not.toBeNull();
  expect(arrival!.searchParams.get('state')).toBe('e2e-state');
  expect(arrival!.searchParams.get('iss')).toBe(metadata.issuer);

  // The client exchanges it and calls the API in the member's name.
  const exchanged = await call(
    client,
    '/api/oauth/token',
    form({
      grant_type: 'authorization_code',
      client_id: clientId,
      code: arrival!.searchParams.get('code')!,
      redirect_uri: REDIRECT,
      code_verifier: verifier,
    }),
  );
  expect(exchanged.status, JSON.stringify(exchanged.body)).toBe(200);
  expect(exchanged.body.scope).toBe('tickets:read');
  const bearer: Call = { headers: { authorization: `Bearer ${exchanged.body.access_token as string}` } };
  const me = await call(client, '/api/v1/me', bearer);
  expect(me.status).toBe(200);
  expect(me.body.email).toBe(email);

  // The member revokes it from My account: refused from the next call.
  await page.goto('/account');
  const card = page.locator('app-oauth-grants-card');
  await expect(card.getByRole('rowheader', { name: 'E2E MCP client' }).first()).toBeVisible();
  await card.getByRole('button', { name: /^Revoke the access of E2E MCP client/ }).first().click();
  await page.getByRole('dialog').getByRole('button', { name: 'Revoke' }).click();
  await expect(card.getByRole('status')).toHaveText('The access is revoked.');
  expect((await call(client, '/api/v1/me', bearer)).status).toBe(401);
});
