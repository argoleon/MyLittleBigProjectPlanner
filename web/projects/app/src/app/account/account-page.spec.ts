/**
 * Integration tests of My account, with the API mocked at the HTTP level
 * and the real translations.
 */
import { Clipboard } from '@angular/cdk/clipboard';
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { MatDialog } from '@angular/material/dialog';
import { provideRouter } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';
import { AccountSession, ApiToken, ApiTokenOptions, LocaleService, Me, OAuthGrant, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { AccountPage } from './account-page';
import { deviceName } from './sessions-dialog';

const ME: Me = {
  id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7a01',
  email: 'lucas.bernard@acme.example',
  displayName: 'Lucas Bernard',
  locale: null,
  timeZone: null,
  hasPassword: true,
  tenantId: 't1',
  tenantRole: 'tenant_admin',
  accountType: 'internal',
};

const TENANT = { id: 't1', slug: 'acme', name: 'Acme Industrie', defaultLocale: 'fr', timeZone: 'Europe/Paris' };

const MEMBERSHIPS = [
  { tenantId: 't1', slug: 'acme', name: 'Acme Industrie', url: 'https://acme.example', accountType: 'internal', tenantRole: 'tenant_admin', current: true },
  { tenantId: 't2', slug: 'services', name: 'Acme Services', url: 'https://services.example', accountType: 'internal', tenantRole: 'member', current: false },
];

const THIS: AccountSession = {
  id: 'a'.repeat(32),
  current: true,
  tenantId: 't1',
  tenantName: 'Acme Industrie',
  browser: 'Firefox',
  os: 'Linux',
  createdAt: '2026-11-11T08:00:00Z',
  lastSeenAt: '2026-11-11T10:00:00Z',
  expiresAt: '2026-11-18T08:00:00Z',
};

const PHONE: AccountSession = {
  ...THIS,
  id: 'b'.repeat(32),
  current: false,
  tenantId: 't2',
  tenantName: 'Acme Services',
  browser: 'Safari',
  os: 'iOS',
  createdAt: '2026-11-10T07:00:00Z',
  lastSeenAt: '2026-11-10T19:00:00Z',
};

const MFA_ON = { enabled: true, backupCodesLeft: 8, requiredByPolicy: false };

const ERP: ApiToken = {
  id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7b01',
  tenantId: 't1',
  tenantSlug: 'acme',
  tenantName: 'Acme Industrie',
  name: 'ERP sync',
  scopes: ['tickets:read', 'time:write'],
  expiresOn: '2027-03-31',
  expiresAt: '2027-03-31T22:00:00Z',
  expired: false,
  lastUsedAt: '2026-12-11T08:30:00Z',
  createdAt: '2026-12-01T08:00:00Z',
};

const IMPORT: ApiToken = {
  ...ERP,
  id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7b02',
  tenantId: 't2',
  tenantSlug: 'services',
  tenantName: 'Acme Services',
  name: 'Portal import',
  scopes: ['tickets:write'],
  expiresOn: '2026-11-20',
  expired: true,
  lastUsedAt: null,
};

const CLAUDE: OAuthGrant = {
  id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7c01',
  tenantId: 't1',
  tenantSlug: 'acme',
  tenantName: 'Acme Industrie',
  clientName: 'Claude',
  clientDynamic: true,
  scopes: ['tickets:read', 'workload:read'],
  grantedAt: '2026-12-10T08:00:00Z',
  lastUsedAt: '2026-12-11T08:30:00Z',
};

const OPTIONS: ApiTokenOptions = {
  scopes: ['tickets:read', 'tickets:write', 'time:write', 'admin'],
  maxLifetimeDays: 365,
  today: '2026-12-11',
  latestExpiry: '2027-12-11',
};

function problem(status: number, code: string, errors: object[] = []) {
  return { type: `urn:mlbpp:problem:${code}`, title: code, status, code, errors };
}

async function open({
  mfa = MFA_ON as object,
  sessions = [THIS, PHONE],
  myResource = null as object | null,
  tokens = [ERP, IMPORT] as ApiToken[],
  grants = [CLAUDE] as OAuthGrant[],
} = {}) {
  localStorage.clear();
  TestBed.configureTestingModule({
    providers: [
      provideRouter([{ path: 'account', component: AccountPage }]),
      provideApi(),
      provideHttpClientTesting(),
      provideI18nTesting(),
      provideMaterialDefaults(),
    ],
  });
  const harness = await RouterTestingHarness.create();
  await harness.navigateByUrl('/account');
  const http = TestBed.inject(HttpTestingController);
  const settle = async () => {
    for (let i = 0; i < 3; i++) {
      await new Promise((resolve) => setTimeout(resolve));
      TestBed.tick();
    }
  };
  const reply = async (match: (url: string, method: string) => boolean, body: object | null, status = 200): Promise<TestRequest> => {
    let request: TestRequest | undefined;
    for (let i = 0; i < 50 && !request; i++) {
      [request] = http.match((r) => match(r.urlWithParams, r.method));
      if (!request) await new Promise((resolve) => setTimeout(resolve, 20));
    }
    if (!request) throw new Error('no matching request');
    request.flush(body, { status, statusText: status < 400 ? 'OK' : 'Error' });
    await settle();
    return request;
  };
  const get = (path: string) => (url: string, method: string) => url === path && method === 'GET';
  await reply(get('/api/v1/me'), ME);
  await reply(get('/api/v1/tenant'), TENANT);
  await reply(get('/api/v1/account/mfa'), mfa);
  await reply(get('/api/v1/me/sessions'), sessions);
  await reply(get('/api/v1/me/memberships'), MEMBERSHIPS);
  await reply(get('/api/v1/me/api-tokens'), tokens);
  await reply(get('/api/v1/me/oauth-grants'), grants);
  await reply(get('/api/v1/themes'), { items: [], default: { kind: 'standard' }, limit: 50, canManage: false });
  await reply(get('/api/v1/me/themes'), { items: [], choice: { kind: 'default' }, limit: 10 });
  // Linked to a resource, or not (404).
  if (myResource) await reply(get('/api/v1/resources/mine'), myResource);
  else await reply(get('/api/v1/resources/mine'), problem(404, 'not_found'), 404);
  const root = () => document.body;
  const page = () => root().querySelector('app-account-page')!;
  const text = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, ' ').trim();
  const click = async (element: Element | null) => {
    (element as HTMLElement).click();
    await settle();
  };
  // The last one opened: a closed one may still be leaving.
  const dialog = () => Array.from(root().querySelectorAll('mat-dialog-container')).at(-1)!;
  const type = async (container: Element, name: string, value: string) => {
    const input = container.querySelector(`input[formcontrolname="${name}"]`) as HTMLInputElement;
    input.value = value;
    input.dispatchEvent(new Event('input'));
    input.dispatchEvent(new Event('blur'));
    await settle();
  };
  const choose = async (selectIndex: number, label: string) => {
    await click(page().querySelectorAll('mat-select')[selectIndex].querySelector('.mat-mdc-select-trigger'));
    await click(Array.from(root().querySelectorAll('mat-option')).find((o) => text(o) === label)!);
  };
  return { http, reply, settle, get, root, page, text, click, dialog, type, choose };
}

/** An arrow key on a closed select, as a keyboard sends it. */
function arrowDown(element: Element): void {
  const event = new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true, cancelable: true });
  Object.defineProperty(event, 'keyCode', { get: () => 40 });
  element.dispatchEvent(event);
}

describe('deviceName', () => {
  it('names what is known of the device', () => {
    expect(deviceName({ browser: 'Firefox', os: 'Linux' })).toBe('Firefox · Linux');
    expect(deviceName({ browser: null, os: 'iOS' })).toBe('iOS');
    expect(deviceName({ browser: null, os: null })).toBeNull();
  });
});

describe('AccountPage', () => {
  afterEach(() => {
    TestBed.inject(MatDialog).closeAll();
    TestBed.inject(HttpTestingController).verify();
  });

  it('shows the organizations, the preferences and the security of the account', async () => {
    const { page, text } = await open();
    expect(text(page().querySelector('h1'))).toBe('My account');
    expect(text(page().querySelector('.eyebrow'))).toBe('Global account · lucas.bernard@acme.example');
    const organizations = Array.from(page().querySelectorAll('.organizations li .row-text, .organizations li .current')).map(text);
    expect(organizations).toEqual([
      'Acme Industrie Organization admin · Internal',
      'Current',
      'Acme Services Member · Internal',
    ]);
    const selects = Array.from(page().querySelectorAll('mat-select')).map(text);
    expect(selects).toEqual(['This device’s language', 'The organization’s (Europe/Paris)', 'Organization default']);
    expect(text(page().querySelector('#mfa-detail'))).toBe('Authenticator app · backup codes left: 8');
    const mfaSwitch = page().querySelector('mat-slide-toggle button[role="switch"]')!;
    expect(mfaSwitch.getAttribute('aria-checked')).toBe('true');
    expect(mfaSwitch.getAttribute('aria-labelledby')).toBe('mfa-label');
    const sessions = Array.from(page().querySelectorAll('.row')).find((r) => r.textContent?.includes('Active sessions'));
    expect(text(sessions?.querySelector('.row-detail'))).toBe('Devices: 2 · latest sign-in Nov 11, 2026, 9:00 AM');
    expect(await axeViolations(page())).toEqual([]);
  });

  it('links to the member’s absences when they are a resource', async () => {
    const { page } = await open({ myResource: { id: 'r1', kind: 'person', displayName: 'Lucas Bernard', accountId: 'me', formerMember: false, active: true, teams: [], site: null, version: 1 } });
    expect(page().querySelector('a.my-absences')?.getAttribute('href')).toBe('/workload/resources/r1');
    expect(page().querySelector('a.my-absences')?.textContent).toContain('My absences');
  });

  it('shows no such link to a member who is no resource', async () => {
    const { page } = await open();
    expect(page().querySelector('a.my-absences')).toBeNull();
  });

  it('applies and saves the language and the time zone at once', async () => {
    const { reply, page, text, choose } = await open();
    await choose(0, 'Français');
    const language = await reply((url, method) => url === '/api/v1/me/preferences' && method === 'PUT', {
      locale: 'fr',
      timeZone: null,
    });
    expect(language.request.body).toEqual({ locale: 'fr', timeZone: null });
    expect(text(page().querySelector('h1'))).toBe('Mon compte');
    expect(text(page().querySelector('[role="status"]'))).toBe('Préférences enregistrées.');

    await choose(1, 'Asia/Tokyo');
    const zone = await reply((url, method) => url === '/api/v1/me/preferences' && method === 'PUT', {
      locale: 'fr',
      timeZone: 'Asia/Tokyo',
    });
    expect(zone.request.body).toEqual({ locale: 'fr', timeZone: 'Asia/Tokyo' });
    // Sign-ins now shown in Tokyo time.
    const sessions = Array.from(page().querySelectorAll('.row')).find((r) => r.textContent?.includes('Sessions actives'));
    expect(text(sessions?.querySelector('.row-detail'))).toContain('17:00');

    await choose(1, 'Celui de l’organisation (Europe/Paris)');
    const reset = await reply((url, method) => url === '/api/v1/me/preferences' && method === 'PUT', {
      locale: 'fr',
      timeZone: null,
    });
    expect(reset.request.body).toEqual({ locale: 'fr', timeZone: null });
  });

  // An arrow key on a closed list saved, and switched the language, at once (RGAA 7.4, L17-US04).
  it('opens the language and time zone lists on an arrow key instead of saving', async () => {
    const { http, page, settle } = await open();
    for (const select of Array.from(page().querySelectorAll('mat-select'))) {
      arrowDown(select);
      await settle();
      expect(select.getAttribute('aria-expanded')).toBe('true');
      document.querySelector<HTMLElement>('.cdk-overlay-backdrop')?.click();
      await settle();
    }
    http.expectNone((request) => request.url === '/api/v1/me/preferences');
    expect(TestBed.inject(LocaleService).language()).toBe('en');
  });

  it('says why preferences are refused', async () => {
    const { reply, page, text, choose } = await open();
    await choose(1, 'Asia/Tokyo');
    await reply(
      (url, method) => url === '/api/v1/me/preferences' && method === 'PUT',
      problem(400, 'validation_failed', [{ field: 'timeZone', code: 'unknown_time_zone' }]),
      400,
    );
    expect(text(page().querySelector('[role="alert"]'))).toBe('Some fields are invalid.');
  });

  it('changes the password with the current one', async () => {
    const { reply, get, page, text, click, dialog, type } = await open();
    await click(page().querySelector('button.change-password'));
    expect(text(dialog().querySelector('h2'))).toBe('Change your password');

    await type(dialog(), 'currentPassword', 'not mine');
    await type(dialog(), 'newPassword', 'a much longer passphrase');
    await type(dialog(), 'confirmation', 'a much longer passphrasE');
    await click(dialog().querySelector('button[type="submit"]'));
    expect(text(dialog().querySelector('mat-error'))).toBe('The two passwords differ.');

    await type(dialog(), 'confirmation', 'a much longer passphrase');
    await click(dialog().querySelector('button[type="submit"]'));
    const wrong = await reply(
      (url) => url === '/api/v1/me/password',
      problem(400, 'validation_failed', [{ field: 'currentPassword', code: 'incorrect' }]),
      400,
    );
    expect(wrong.request.body).toEqual({ currentPassword: 'not mine', newPassword: 'a much longer passphrase' });
    expect(text(dialog().querySelector('mat-error'))).toBe('This is not your current password.');

    await type(dialog(), 'currentPassword', 'correct horse battery staple');
    await click(dialog().querySelector('mat-checkbox input'));
    await click(dialog().querySelector('button[type="submit"]'));
    const changed = await reply((url) => url === '/api/v1/me/password', null, 204);
    expect(changed.request.body).toEqual({
      currentPassword: 'correct horse battery staple',
      newPassword: 'a much longer passphrase',
      revokeAccess: true,
    });
    await reply(get('/api/v1/me/sessions'), [THIS]);
    expect(text(page().querySelector('[role="status"]'))).toBe('Password changed. Your other sessions are signed out.');
  });

  it('tells an account of the organization’s directory that it has no password', async () => {
    const { reply, page, click, dialog, type, text } = await open();
    await click(page().querySelector('button.change-password'));
    await type(dialog(), 'currentPassword', 'anything');
    await type(dialog(), 'newPassword', 'a much longer passphrase');
    await type(dialog(), 'confirmation', 'a much longer passphrase');
    await click(dialog().querySelector('button[type="submit"]'));
    await reply((url) => url === '/api/v1/me/password', problem(409, 'account.no_password'), 409);
    expect(text(dialog().querySelector('[role="alert"]'))).toBe(
      'Your organization signs you in: your account has no password to change.',
    );
  });

  it('lists the sessions and signs out another device', async () => {
    const { reply, get, page, text, click, dialog } = await open();
    await click(page().querySelector('button.manage-sessions'));
    await reply(get('/api/v1/me/sessions'), [THIS, PHONE]);
    const rows = Array.from(dialog().querySelectorAll('li'));
    expect(text(rows[0].querySelector('.device'))).toBe('Firefox · Linux This session');
    expect(rows[0].querySelector('button')).toBeNull();
    expect(text(rows[1].querySelector('.device'))).toBe('Safari · iOS');
    expect(text(rows[1].querySelector('.detail'))).toBe('Acme Services · latest activity Nov 10, 2026, 8:00 PM');
    expect(await axeViolations(dialog())).toEqual([]);

    await click(dialog().querySelector('button[aria-label="Sign out the session on Safari · iOS"]'));
    const revoked = await reply((url) => url === `/api/v1/me/sessions/${PHONE.id}`, null, 204);
    expect(revoked.request.method).toBe('DELETE');
    await reply(get('/api/v1/me/sessions'), [THIS]);
    expect(text(dialog().querySelector('[role="status"]'))).toBe('Session signed out.');
    expect(dialog().querySelectorAll('li').length).toBe(1);

    TestBed.inject(MatDialog).closeAll();
    await reply(get('/api/v1/me/sessions'), [THIS]);
  });

  it('lists the API tokens of every organization, with their scopes, expiry and last use', async () => {
    const { page, text } = await open();
    const card = page().querySelector('app-api-tokens-card')!;
    expect(text(card.querySelector('h2'))).toBe('Personal API tokens');
    const rows = Array.from(card.querySelectorAll('tr.mat-mdc-row')).map((row) =>
      Array.from(row.querySelectorAll('th, td')).map((cell) =>
        cell.querySelector('li') ? Array.from(cell.querySelectorAll('li')).map(text).join(' ') : text(cell),
      ),
    );
    expect(rows).toEqual([
      ['ERP sync', 'Acme Industrie', 'tickets:read time:write', 'Mar 31, 2027', 'Dec 11, 2026, 9:30 AM', 'delete'],
      ['Portal import', 'Acme Services', 'tickets:write', 'Nov 20, 2026 Expired', 'Never', 'delete'],
    ]);
    expect(card.querySelector('button[aria-label="Revoke the token ERP sync (Acme Industrie)"]')).not.toBeNull();
    expect(await axeViolations(card)).toEqual([]);
  });

  it('says when the account has no API token', async () => {
    const { page, text } = await open({ tokens: [] });
    const card = page().querySelector('app-api-tokens-card')!;
    expect(text(card.querySelector('ui-empty-state'))).toContain('No API token');
    expect(card.querySelector('table')).toBeNull();
  });

  it('revokes a token once confirmed', async () => {
    const { reply, get, page, text, click, dialog } = await open();
    const card = page().querySelector('app-api-tokens-card')!;
    const revoke = card.querySelector('button[aria-label="Revoke the token Portal import (Acme Services)"]');
    await click(revoke);
    expect(text(dialog().querySelector('h2'))).toBe('Revoke the token “Portal import”?');
    expect(text(dialog().querySelector('p'))).toContain('Acme Services');
    // Cancelled: nothing is sent.
    await click(Array.from(dialog().querySelectorAll('button')).find((b) => text(b) === 'Cancel')!);
    await click(revoke);
    await click(Array.from(dialog().querySelectorAll('button')).find((b) => text(b) === 'Revoke')!);
    const revoked = await reply((url) => url === `/api/v1/me/api-tokens/${IMPORT.id}`, null, 204);
    expect(revoked.request.method).toBe('DELETE');
    await reply(get('/api/v1/me/api-tokens'), [ERP]);
    expect(text(card.querySelector('[role="status"]'))).toBe('The token is revoked.');
    expect(card.querySelectorAll('tr.mat-mdc-row').length).toBe(1);
  });

  it('lists the authorized applications, with their organization, scopes and last use', async () => {
    const { page, text } = await open();
    const card = page().querySelector('app-oauth-grants-card')!;
    expect(text(card.querySelector('h2'))).toBe('Authorized applications');
    const rows = Array.from(card.querySelectorAll('tr.mat-mdc-row')).map((row) =>
      Array.from(row.querySelectorAll('th, td')).map((cell) =>
        cell.querySelector('li') ? Array.from(cell.querySelectorAll('li')).map(text).join(' ') : text(cell),
      ),
    );
    expect(rows).toEqual([
      ['Claude', 'Acme Industrie', 'tickets:read workload:read', 'Dec 10, 2026', 'Dec 11, 2026, 9:30 AM', 'delete'],
    ]);
    expect(await axeViolations(card)).toEqual([]);
  });

  it('says when no application is authorized', async () => {
    const { page, text } = await open({ grants: [] });
    const card = page().querySelector('app-oauth-grants-card')!;
    expect(text(card.querySelector('ui-empty-state'))).toContain('No authorized application');
  });

  it('revokes the access of an application once confirmed', async () => {
    const { reply, get, page, text, click, dialog } = await open();
    const card = page().querySelector('app-oauth-grants-card')!;
    await click(card.querySelector('button[aria-label="Revoke the access of Claude (Acme Industrie)"]'));
    expect(text(dialog().querySelector('h2'))).toBe('Revoke the access of “Claude”?');
    await click(Array.from(dialog().querySelectorAll('button')).find((b) => text(b) === 'Revoke')!);
    const revoked = await reply((url) => url === `/api/v1/me/oauth-grants/${CLAUDE.id}`, null, 204);
    expect(revoked.request.method).toBe('DELETE');
    await reply(get('/api/v1/me/oauth-grants'), []);
    expect(text(card.querySelector('[role="status"]'))).toBe('The access is revoked.');
  });

  it('creates a token and shows its value once', async () => {
    const { reply, get, page, text, click, dialog, type } = await open({ tokens: [] });
    await click(page().querySelector('app-api-tokens-card button.create'));
    expect(text(dialog().querySelector('h2'))).toBe('Create an API token');
    await reply(get('/api/v1/me/api-tokens/options'), OPTIONS);
    const scopes = Array.from(dialog().querySelectorAll('mat-checkbox')).map((c) => text(c.querySelector('.scope')));
    expect(scopes).toEqual(['tickets:read', 'tickets:write', 'time:write', 'admin']);
    const hints = Array.from(dialog().querySelectorAll('mat-hint')).map((hint) => text(hint));
    expect(hints).toContain('At most 365 days: until Dec 11, 2027.');
    expect(await axeViolations(dialog())).toEqual([]);

    // Neither a name nor a scope: nothing is sent.
    await click(dialog().querySelector('button[type="submit"]'));
    expect(text(dialog().querySelector('mat-error'))).toBe('This field is required.');
    expect(text(dialog().querySelector('#scopes-error'))).toBe('Choose at least one scope.');

    await type(dialog(), 'name', '  ERP sync ');
    const tick = async (scope: string) => {
      const box = Array.from(dialog().querySelectorAll('mat-checkbox')).find((c) => text(c.querySelector('.scope')) === scope)!;
      await click(box.querySelector('input'));
    };
    await tick('time:write');
    await tick('tickets:read');
    await click(dialog().querySelector('button[type="submit"]'));
    const created = await reply((url, method) => url === '/api/v1/me/api-tokens' && method === 'POST', {
      token: { ...ERP, lastUsedAt: null },
      value: 'mlbpp_pat_AbCdEf012345' + 's'.repeat(43),
    }, 201);
    // 30 days ahead by default.
    expect(created.request.body).toEqual({ name: 'ERP sync', scopes: ['tickets:read', 'time:write'], expiresOn: '2027-01-10' });

    expect(text(dialog().querySelector('h2'))).toBe('Token created');
    expect(text(dialog().querySelector('.warning'))).toContain('it will never be shown again');
    const value = dialog().querySelector('input.value') as HTMLInputElement;
    expect(value.value).toBe('mlbpp_pat_AbCdEf012345' + 's'.repeat(43));
    expect(value.readOnly).toBe(true);
    const copied: string[] = [];
    TestBed.inject(Clipboard).copy = (text: string) => copied.push(text) > 0;
    await click(dialog().querySelector('button.copy'));
    expect(copied).toEqual([value.value]);
    expect(text(dialog().querySelector('.copied'))).toBe('Token copied to the clipboard.');
    expect(await axeViolations(dialog())).toEqual([]);

    await click(dialog().querySelector('button.done'));
    await reply(get('/api/v1/me/api-tokens'), [ERP]);
    expect(page().querySelectorAll('app-api-tokens-card tr.mat-mdc-row').length).toBe(1);
  });

  it('shows why a token is refused', async () => {
    const { reply, get, page, text, click, dialog, type } = await open({ tokens: [] });
    await click(page().querySelector('app-api-tokens-card button.create'));
    await reply(get('/api/v1/me/api-tokens/options'), OPTIONS);
    await type(dialog(), 'name', 'Admin script');
    await click(Array.from(dialog().querySelectorAll('mat-checkbox input')).at(-1)!);
    await click(dialog().querySelector('button[type="submit"]'));
    await reply(
      (url, method) => url === '/api/v1/me/api-tokens' && method === 'POST',
      problem(400, 'validation_failed', [
        { field: 'scopes', code: 'not_entitled' },
        { field: 'expiresOn', code: 'too_far' },
      ]),
      400,
    );
    expect(text(dialog().querySelector('mat-error'))).toBe('Beyond the organization’s longest lifetime.');

    await click(dialog().querySelector('button[type="submit"]'));
    await reply((url, method) => url === '/api/v1/me/api-tokens' && method === 'POST', problem(409, 'api_token.limit'), 409);
    expect(text(dialog().querySelector('[role="alert"]'))).toBe(
      'You have the maximum number of active tokens in this organization (50).',
    );
    // Still the form: no value was shown.
    expect(dialog().querySelector('input.value')).toBeNull();
  });

  it('opens two-step verification from its switch, which only follows what holds', async () => {
    const { reply, get, page, text, click, dialog } = await open({ mfa: { enabled: false, backupCodesLeft: 0, requiredByPolicy: false } });
    expect(text(page().querySelector('#mfa-detail'))).toBe('Off: your password alone signs you in.');
    const mfaSwitch = page().querySelector('mat-slide-toggle button[role="switch"]')!;
    await click(mfaSwitch);
    expect(mfaSwitch.getAttribute('aria-checked')).toBe('false');
    expect(text(dialog().querySelector('h2'))).toBe('Two-step verification');
    await reply(get('/api/v1/account/mfa'), { enabled: false, backupCodesLeft: 0, requiredByPolicy: false });
    // Not enabled: the dialog starts the enrollment, with the password.
    const password = dialog().querySelector<HTMLInputElement>('input[type="password"]')!;
    password.value = 'correct horse battery';
    password.dispatchEvent(new Event('input'));
    await click(dialog().querySelector('form button[type="submit"]')!);
    await reply((url) => url === '/api/v1/account/mfa/setup', {
      otpauthUri: 'otpauth://totp/MLBPP:lucas?secret=JBSWY3DPEHPK3PXP',
      secret: 'JBSWY3DPEHPK3PXP',
      qrCodeSvg: '<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"></svg>',
    });
    TestBed.inject(MatDialog).closeAll();
    await reply(get('/api/v1/account/mfa'), MFA_ON);
    expect(mfaSwitch.getAttribute('aria-checked')).toBe('true');
  });
});
