/**
 * Integration tests of the OAuth consent page (L15-US03), with the API mocked
 * at the HTTP level and the real translations.
 */
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { Router, provideRouter } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';
import { LEAVE_APPLICATION, authGuard, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { AuthorizePage, scopeIcon } from './authorize-page';

const REQUEST = {
  client_id: 'mlbpp_client_abcdefghijklmnopqrstuv',
  redirect_uri: 'https://claude.ai/api/mcp/auth_callback',
  response_type: 'code',
  scope: 'tickets:read workload:read',
  state: 'xyz',
  code_challenge: 'E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM',
  code_challenge_method: 'S256',
  resource: 'https://acme.example.org/mcp',
};

const URL_OF_REQUEST = `/oauth/authorize?${new URLSearchParams(REQUEST).toString()}`;

const VIEW = {
  client: { name: 'Claude', dynamic: true, returnsTo: 'claude.ai' },
  tenant: { name: 'Acme Industrie', url: 'https://acme.example.org' },
  scopes: ['tickets:read', 'workload:read'],
};

const SESSION = {
  account: { id: 'a1', email: 'lucas@acme.example', displayName: 'Lucas Bernard', locale: null, tenantRole: 'member' },
  stage: 'complete',
  csrfToken: 'csrf',
  expiresAt: '2026-12-20T09:00:00Z',
};

function problem(status: number, code: string) {
  return { type: `urn:mlbpp:problem:${code}`, title: code, status, code };
}

async function open({ session = SESSION as object | null } = {}) {
  localStorage.clear();
  const leave = vi.fn<(url: string) => void>();
  TestBed.configureTestingModule({
    providers: [
      provideRouter([
        { path: 'oauth/authorize', component: AuthorizePage, canActivate: [authGuard] },
        { path: '**', children: [] },
      ]),
      provideApi(),
      provideHttpClientTesting(),
      provideI18nTesting(),
      provideMaterialDefaults(),
      { provide: LEAVE_APPLICATION, useValue: leave },
    ],
  });
  const http = TestBed.inject(HttpTestingController);
  const harness = await RouterTestingHarness.create();
  const navigated = harness.navigateByUrl(URL_OF_REQUEST);
  const settle = async () => {
    for (let i = 0; i < 3; i++) {
      await new Promise((resolve) => setTimeout(resolve));
      TestBed.tick();
    }
  };
  const reply = async (url: string, body: object | null, status = 200): Promise<TestRequest> => {
    let request: TestRequest | undefined;
    for (let i = 0; i < 50 && !request; i++) {
      [request] = http.match((r) => r.url === url);
      if (!request) await new Promise((resolve) => setTimeout(resolve, 20));
    }
    if (!request) throw new Error(`no request to ${url}`);
    request.flush(body, { status, statusText: status < 400 ? 'OK' : 'Error' });
    await settle();
    return request;
  };
  if (session) await reply('/api/v1/auth/session', session);
  else await reply('/api/v1/auth/session', problem(401, 'unauthenticated'), 401);
  await navigated;
  await settle();
  const root = () => document.body;
  const text = (selector: string) => root().querySelector(selector)?.textContent?.replace(/\s+/g, ' ').trim();
  const click = async (element: Element | null) => {
    (element as HTMLElement).click();
    await settle();
  };
  return { http, reply, root, text, click, leave };
}

describe('AuthorizePage', () => {
  afterEach(() => TestBed.inject(HttpTestingController).verify());

  it('signs in first, coming back with the whole request', async () => {
    await open({ session: null });
    const url = TestBed.inject(Router).url;
    expect(url.startsWith('/sign-in?returnUrl=')).toBe(true);
    const back = new URL(new URL(url, 'https://x').searchParams.get('returnUrl')!, 'https://x');
    expect(back.pathname).toBe('/oauth/authorize');
    expect(Object.fromEntries(back.searchParams)).toEqual(REQUEST);
  });

  it('shows who asks, for which organization and which scopes', async () => {
    const { reply, root, text } = await open();
    const asked = await reply('/api/v1/oauth/authorization', VIEW);
    expect(Object.fromEntries(asked.request.params.keys().map((k) => [k, asked.request.params.get(k)]))).toEqual(REQUEST);
    expect(text('h1')).toBe('Claude asks for access to your account');
    expect(text('.subtitle')).toBe(
      'Signed in as Lucas Bernard. Claude will act on your behalf, with your permissions limited to what follows.',
    );
    expect(text('.returns')).toContain('You will then go back to claude.ai.');
    expect(text('.self-registered')).toContain('registered itself');
    expect(text('.organization-name')).toBe('Acme Industrie');
    expect(text('.organization-url')).toBe('https://acme.example.org');
    expect(Array.from(root().querySelectorAll('.scope-label')).map((e) => e.textContent?.trim())).toEqual([
      'Read tickets, search, boards, sprints and versions',
      'Read resources, teams, calendars, workload and the Gantt chart',
    ]);
    expect(await axeViolations(root().querySelector('ui-auth-layout')!)).toEqual([]);
  });

  it('authorizes, then goes back to the application with the code', async () => {
    const { reply, root, click, leave } = await open();
    await reply('/api/v1/oauth/authorization', VIEW);
    await click(root().querySelector('button.approve'));
    expect((root().querySelector('button.refuse') as HTMLButtonElement).disabled).toBe(true);
    const decided = await reply('/api/v1/oauth/authorization', {
      redirectTo: `${REQUEST.redirect_uri}?code=mlbpp_oac_x&state=xyz&iss=https%3A%2F%2Facme.example.org`,
    });
    expect(decided.request.method).toBe('POST');
    expect(decided.request.body).toEqual({ request: REQUEST, approve: true });
    expect(leave).toHaveBeenCalledWith(`${REQUEST.redirect_uri}?code=mlbpp_oac_x&state=xyz&iss=https%3A%2F%2Facme.example.org`);
  });

  it('refuses, and the application learns it', async () => {
    const { reply, root, click, leave } = await open();
    await reply('/api/v1/oauth/authorization', VIEW);
    await click(root().querySelector('button.refuse'));
    const decided = await reply('/api/v1/oauth/authorization', { redirectTo: `${REQUEST.redirect_uri}?error=access_denied&state=xyz` });
    expect(decided.request.body).toEqual({ request: REQUEST, approve: false });
    expect(leave).toHaveBeenCalledWith(`${REQUEST.redirect_uri}?error=access_denied&state=xyz`);
  });

  it('sends a request refused at once straight back to the application', async () => {
    const { reply, leave } = await open();
    await reply('/api/v1/oauth/authorization', { redirectTo: `${REQUEST.redirect_uri}?error=invalid_request&state=xyz` });
    expect(leave).toHaveBeenCalledWith(`${REQUEST.redirect_uri}?error=invalid_request&state=xyz`);
  });

  it('asks before going back to an application that registered itself', async () => {
    const { reply, root, text, click, leave } = await open();
    const redirectTo = `${REQUEST.redirect_uri}?error=invalid_request&state=xyz`;
    await reply('/api/v1/oauth/authorization', { redirectTo, client: VIEW.client });
    expect(leave).not.toHaveBeenCalled();
    expect(text('h1')).toBe('This authorization request cannot be accepted');
    expect(text('.returns')).toContain('claude.ai');
    expect(root().querySelector('button.approve')).toBeNull();
    expect(await axeViolations(root())).toEqual([]);
    await click(root().querySelector('button.go-back'));
    expect(leave).toHaveBeenCalledWith(redirectTo);
  });

  it('goes straight back to an application an admin registered', async () => {
    const { reply, leave } = await open();
    const redirectTo = `${REQUEST.redirect_uri}?error=invalid_request&state=xyz`;
    await reply('/api/v1/oauth/authorization', { redirectTo, client: { ...VIEW.client, dynamic: false } });
    expect(leave).toHaveBeenCalledWith(redirectTo);
  });

  it('never sends a member to an address the application did not register', async () => {
    const { reply, text, root, leave } = await open();
    await reply('/api/v1/oauth/authorization', problem(400, 'oauth.invalid_redirect_uri'), 400);
    expect(text('h1')).toBe('This authorization request cannot be accepted');
    expect(text('ui-error-state p')).toBe('This application asked to send you to an address it did not register.');
    expect(root().querySelector('ui-error-state button')).toBeNull();
    expect(root().querySelector('button.approve')).toBeNull();
    expect(leave).not.toHaveBeenCalled();
  });

  it('keeps the page when the decision fails', async () => {
    const { reply, root, click, text, leave } = await open();
    await reply('/api/v1/oauth/authorization', VIEW);
    await click(root().querySelector('button.approve'));
    await reply('/api/v1/oauth/authorization', problem(400, 'oauth.invalid_client'), 400);
    expect(text('[role="alert"]')).toBe('This application is unknown in this organization.');
    expect((root().querySelector('button.approve') as HTMLButtonElement).disabled).toBe(false);
    expect(leave).not.toHaveBeenCalled();
  });
});

describe('scopeIcon', () => {
  it('names the family of a scope', () => {
    expect(scopeIcon('tickets:write')).toBe('confirmation_number');
    expect(scopeIcon('admin')).toBe('admin_panel_settings');
  });
});
