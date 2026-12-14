/**
 * Integration tests of the "Service accounts" tab of the administration
 * (L15-US04), with the API mocked at the HTTP level and the real
 * translations.
 */
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { MatDialog } from '@angular/material/dialog';
import { provideRouter } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';
import { ApiTokenOptions, ServiceAccount, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { AdminPage } from './admin-page';
import { ServiceAccountsTab } from './service-accounts-tab';

const ERP: ServiceAccount = {
  id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7a40',
  name: 'ERP sync',
  description: 'Nightly import of the orders',
  tenantRole: 'member',
  disabled: false,
  disabledAt: null,
  createdByName: 'Claire Martin',
  activeTokens: 2,
  lastUsedAt: null,
  createdAt: '2026-12-01T08:00:00Z',
  version: 3,
};

const OPTIONS: ApiTokenOptions = {
  scopes: ['tickets:read', 'tickets:write'],
  maxLifetimeDays: 365,
  today: '2026-12-11',
  latestExpiry: '2027-12-11',
};

const TOKEN = {
  id: '0194f0a2-7c1e-7d3a-9b2f-3c4d5e6f7a41',
  tenantId: 't',
  tenantSlug: 'acme',
  tenantName: 'Acme Industrie',
  name: 'Nightly',
  scopes: ['tickets:write'],
  expiresOn: '2027-01-10',
  expiresAt: '2027-01-10T23:00:00Z',
  expired: false,
  lastUsedAt: null,
  createdAt: '2026-12-11T08:00:00Z',
};

function problem(status: number, code: string, errors: object[] = []) {
  return { type: `urn:mlbpp:problem:${code}`, title: code, status, code, errors };
}

async function open(accounts: object[] = [ERP]) {
  localStorage.clear();
  TestBed.configureTestingModule({
    providers: [
      provideRouter([
        { path: 'admin', component: AdminPage, children: [{ path: 'service-accounts', component: ServiceAccountsTab }] },
      ]),
      provideApi(),
      provideHttpClientTesting(),
      provideI18nTesting(),
      provideMaterialDefaults(),
    ],
  });
  const harness = await RouterTestingHarness.create();
  await harness.navigateByUrl('/admin/service-accounts');
  const http = TestBed.inject(HttpTestingController);
  const settle = async () => {
    for (let i = 0; i < 3; i++) {
      await new Promise((resolve) => setTimeout(resolve));
      TestBed.tick();
    }
  };
  const reply = async (
    match: (url: string, method: string) => boolean,
    body: object | null,
    status = 200,
  ): Promise<TestRequest> => {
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
  const isList = (url: string, method: string) => url === '/api/v1/tenant/service-accounts' && method === 'GET';
  await reply((url) => url === '/api/v1/tenant', {
    id: 't',
    slug: 'acme',
    name: 'Acme Industrie',
    defaultLocale: 'fr',
    timeZone: 'Europe/Paris',
  });
  await reply(isList, accounts);
  const root = () => document.body;
  const text = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, ' ').trim();
  const click = async (element: Element | null) => {
    (element as HTMLElement).click();
    await settle();
  };
  // The dialog on top: the token dialog opens over the tokens one.
  const dialog = () => Array.from(root().querySelectorAll('mat-dialog-container')).at(-1)!;
  const type = async (container: Element, name: string, value: string) => {
    const input = container.querySelector(`[formcontrolname="${name}"]`) as HTMLInputElement;
    input.value = value;
    input.dispatchEvent(new Event('input'));
    await settle();
  };
  return { reply, settle, root, text, click, dialog, type, isList };
}

describe('ServiceAccountsTab', () => {
  afterEach(() => {
    TestBed.inject(MatDialog).closeAll();
    TestBed.inject(HttpTestingController).verify();
  });

  it('lists the service accounts with their role, status and tokens', async () => {
    const { root, text } = await open([ERP, { ...ERP, id: 'b', name: 'Backup', disabled: true, activeTokens: 0 }]);
    const rows = root().querySelectorAll('tr[mat-row]');
    expect(rows.length).toBe(2);
    const cells = Array.from(rows[0].querySelectorAll('td')).map((cell) => text(cell));
    expect(cells.slice(0, 5)).toEqual(['ERP syncNightly import of the orders', 'Member', 'Status: Enabled', '2', 'Never']);
    expect(text(rows[1].querySelectorAll('td')[2])).toBe('Status: Disabled');
    expect(root().querySelector('button[aria-label="Disable ERP sync"]')).not.toBeNull();
    expect(root().querySelector('button[aria-label="Enable Backup"]')).not.toBeNull();
    expect(await axeViolations(root().querySelector('app-admin-page')!)).toEqual([]);
  });

  it('shows an empty state, then creates a service account and opens its tokens', async () => {
    const { root, text, click, reply, dialog, type, isList } = await open([]);
    expect(text(root().querySelector('ui-empty-state [role="heading"]'))).toBe('No service account yet');
    await click(root().querySelector('.invite'));
    expect(text(dialog().querySelector('h2'))).toBe('New service account');
    expect(await axeViolations(dialog())).toEqual([]);

    // No name: nothing is sent.
    await click(dialog().querySelector('button[type="submit"]'));
    expect(text(dialog().querySelector('mat-error'))).toBe('This field is required.');

    await type(dialog(), 'name', ' ERP sync ');
    await click(dialog().querySelector('button[type="submit"]'));
    const isCreate = (url: string, method: string) => url === '/api/v1/tenant/service-accounts' && method === 'POST';
    await reply(isCreate, problem(409, 'service_account.name_taken', [{ field: 'name', code: 'taken' }]), 409);
    expect(text(dialog().querySelector('mat-error'))).toBe('This value is already used.');

    await type(dialog(), 'name', 'ERP import');
    await type(dialog(), 'description', 'Orders');
    await click(dialog().querySelector('button[type="submit"]'));
    const created = await reply(isCreate, { ...ERP, name: 'ERP import', activeTokens: 0 }, 201);
    expect(created.request.body).toEqual({ name: 'ERP import', description: 'Orders', tenantRole: 'member' });
    expect(created.request.headers.get('Idempotency-Key')).toMatch(/^[0-9a-f-]{36}$/);
    await reply(isList, [{ ...ERP, name: 'ERP import' }]);
    expect(text(root().querySelector('app-service-accounts-tab [role="status"]'))).toBe(
      'ERP import created. Create its first token.',
    );

    // Its tokens open right away.
    expect(text(dialog().querySelector('h2'))).toBe('Tokens of ERP import');
    await reply((url) => url === `/api/v1/tenant/service-accounts/${ERP.id}/tokens`, []);
    expect(text(dialog().querySelector('ui-empty-state [role="heading"]'))).toBe('No token');
  });

  it('changes the role of a service account, with its version', async () => {
    const { root, click, reply, dialog, isList } = await open();
    await click(root().querySelector('button[aria-label="Edit ERP sync"]'));
    expect((dialog().querySelector('input[formcontrolname="name"]') as HTMLInputElement).value).toBe('ERP sync');
    await click(dialog().querySelector('mat-select'));
    const option = Array.from(root().querySelectorAll('mat-option')).find((o) => o.textContent?.includes('Configuration admin'));
    await click(option!);
    await click(dialog().querySelector('button[type="submit"]'));
    const updated = await reply(
      (url, method) => url === `/api/v1/tenant/service-accounts/${ERP.id}` && method === 'PUT',
      { ...ERP, tenantRole: 'configuration_admin', version: 4 },
    );
    expect(updated.request.headers.get('If-Match')).toBe('"3"');
    expect(updated.request.body).toEqual({
      name: 'ERP sync',
      description: 'Nightly import of the orders',
      tenantRole: 'configuration_admin',
      disabled: false,
    });
    await reply(isList, [ERP]);
  });

  it('disables a service account after confirmation, and enables it again', async () => {
    const { root, text, click, reply, dialog, isList } = await open();
    await click(root().querySelector('button[aria-label="Disable ERP sync"]'));
    expect(text(dialog().querySelector('h2'))).toBe('Disable this service account?');
    await click(Array.from(dialog().querySelectorAll('button')).find((b) => text(b) === 'Disable')!);
    const isUpdate = (url: string, method: string) => url === `/api/v1/tenant/service-accounts/${ERP.id}` && method === 'PUT';
    const disabled = await reply(isUpdate, { ...ERP, disabled: true, version: 4 });
    expect(disabled.request.headers.get('If-Match')).toBe('"3"');
    expect(disabled.request.body).toEqual({
      name: 'ERP sync',
      description: 'Nightly import of the orders',
      tenantRole: 'member',
      disabled: true,
    });
    await reply(isList, [{ ...ERP, disabled: true, version: 4 }]);
    expect(text(root().querySelector('[role="status"]'))).toBe('ERP sync disabled: its tokens are refused.');

    // Enabling needs no confirmation.
    await click(root().querySelector('button[aria-label="Enable ERP sync"]'));
    const enabled = await reply(isUpdate, { ...ERP, version: 5 });
    expect(enabled.request.headers.get('If-Match')).toBe('"4"');
    expect((enabled.request.body as { disabled: boolean }).disabled).toBe(false);
    await reply(isList, [{ ...ERP, version: 5 }]);
    expect(text(root().querySelector('[role="status"]'))).toBe('ERP sync enabled: its tokens work again.');
  });

  it('creates a token of a service account, shown once, and revokes one', async () => {
    const { root, text, click, reply, dialog, type, isList } = await open();
    await click(root().querySelector('button.tokens'));
    const tokensPath = `/api/v1/tenant/service-accounts/${ERP.id}/tokens`;
    await reply((url, method) => url === tokensPath && method === 'GET', [TOKEN]);
    expect(text(dialog().querySelector('h2'))).toBe('Tokens of ERP sync');
    expect(text(dialog().querySelector('tr[mat-row] th'))).toBe('Nightly');
    expect(await axeViolations(dialog())).toEqual([]);

    await click(dialog().querySelector('button.create'));
    expect(text(dialog().querySelector('h2'))).toBe('New token for ERP sync');
    // Its options: the scopes its tenant role allows.
    await reply((url) => url === `${tokensPath}/options`, OPTIONS);
    const scopes = Array.from(dialog().querySelectorAll('mat-checkbox')).map((c) => text(c.querySelector('.scope')));
    expect(scopes).toEqual(['tickets:read', 'tickets:write']);
    await type(dialog(), 'name', 'Weekly');
    await click(dialog().querySelector('mat-checkbox input'));
    await click(dialog().querySelector('button[type="submit"]'));
    const created = await reply((url, method) => url === tokensPath && method === 'POST', {
      token: { ...TOKEN, name: 'Weekly', scopes: ['tickets:read'] },
      value: 'mlbpp_pat_AbCdEf012345' + 's'.repeat(43),
    }, 201);
    expect(created.request.body).toEqual({ name: 'Weekly', scopes: ['tickets:read'], expiresOn: '2027-01-10' });
    expect((dialog().querySelector('input.value') as HTMLInputElement).value).toBe('mlbpp_pat_AbCdEf012345' + 's'.repeat(43));
    await click(dialog().querySelector('button.done'));
    await reply((url, method) => url === tokensPath && method === 'GET', [TOKEN, { ...TOKEN, id: 'w', name: 'Weekly' }]);
    expect(dialog().querySelectorAll('tr[mat-row]').length).toBe(2);

    // Revoked after confirmation.
    await click(dialog().querySelector('button[aria-label="Revoke the token Nightly"]'));
    expect(text(dialog().querySelector('h2'))).toBe('Revoke this token?');
    await click(Array.from(dialog().querySelectorAll('button')).find((b) => text(b) === 'Revoke')!);
    const revoked = await reply((url) => url === `${tokensPath}/${TOKEN.id}`, null, 204);
    expect(revoked.request.method).toBe('DELETE');
    await reply((url, method) => url === tokensPath && method === 'GET', [{ ...TOKEN, id: 'w', name: 'Weekly' }]);
    expect(text(dialog().querySelector('[role="status"]'))).toBe('The token is revoked.');

    TestBed.inject(MatDialog).closeAll();
    await reply(isList, [ERP]);
  });

  it('offers no new token for a disabled service account', async () => {
    const { root, text, click, reply, dialog } = await open([{ ...ERP, disabled: true }]);
    await click(root().querySelector('button.tokens'));
    await reply((url) => url === `/api/v1/tenant/service-accounts/${ERP.id}/tokens`, []);
    expect((dialog().querySelector('button.create') as HTMLButtonElement).disabled).toBe(true);
    expect(text(dialog().querySelector('.message'))).toContain('This service account is disabled');
  });
});
