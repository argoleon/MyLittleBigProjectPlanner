/**
 * Tests of the platform administration (L18-US04), the API mocked at the
 * HTTP level and the real translations: the list of organizations (search,
 * pages, one being deleted), one created, changed, refused, deleted by
 * typing its name, exported; an account found by its email and erased, or
 * not; who is let in; accessibility.
 */
import { Type } from '@angular/core';
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { ActivatedRouteSnapshot, Router, RouterStateSnapshot, UrlTree, provideRouter } from '@angular/router';
import { AuthService, PlatformAccount, PlatformTenant, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { AccountsTab } from './accounts-tab';
import { FirstAdminCard } from './first-admin-card';
import { OrganizationPage } from './organization-page';
import { ORGANIZATIONS_POLL_MS, OrganizationsTab } from './organizations-tab';
import { platformAdminGuard, quotaInBytes, quotaInGigabytes } from './platform';

const ACME: PlatformTenant = {
  id: 't1',
  slug: 'acme',
  url: 'https://acme.planner.example',
  name: 'Acme Industrie',
  defaultLocale: 'en',
  timeZone: 'Europe/Paris',
  defaultCapacityMinutes: [420, 420, 420, 420, 210, 0, 0],
  overloadTolerancePercent: 10,
  overloadMode: 'warning',
  storageQuotaBytes: 2_500_000_000,
  apiRateLimitPerMinute: 900,
  status: 'active',
  version: 3,
  createdAt: '2026-11-10T09:00:00Z',
  updatedAt: '2026-11-10T09:00:00Z',
};
const GLOBEX: PlatformTenant = { ...ACME, id: 't2', slug: 'globex', name: 'Globex', storageQuotaBytes: null, apiRateLimitPerMinute: null };
const LIST = '/api/v1/platform/tenants';

const ACCOUNT: PlatformAccount = {
  id: 'a1',
  email: 'lucas.bernard@acme.example',
  displayName: 'Lucas Bernard',
  platformAdmin: false,
  createdAt: '2026-11-10T09:00:00Z',
  tenants: [
    { id: 't1', slug: 'acme', name: 'Acme Industrie', accountType: 'internal', tenantRole: 'member', lastAdmin: false },
    { id: 't2', slug: 'globex', name: 'Globex', accountType: 'external', tenantRole: 'member', lastAdmin: false },
  ],
};

function setup() {
  TestBed.configureTestingModule({
    providers: [
      provideRouter([{ path: '**', children: [] }]),
      provideApi(),
      provideHttpClientTesting(),
      provideI18nTesting(),
      provideMaterialDefaults(),
    ],
  });
  const http = TestBed.inject(HttpTestingController);
  const settle = async (ms = 20) => {
    for (let i = 0; i < 4; i++) {
      await new Promise((resolve) => setTimeout(resolve, ms));
      TestBed.tick();
    }
  };
  const next = async (method: string, url: string): Promise<TestRequest> => {
    for (let i = 0; i < 50; i++) {
      const [request] = http.match((r) => r.method === method && r.url === url);
      if (request) return request;
      await settle(5);
    }
    throw new Error(`no ${method} ${url}`);
  };
  const answer = async (method: string, url: string, body: object | null, status = 200) => {
    const request = await next(method, url);
    request.flush(body, { status, statusText: status < 400 ? 'OK' : 'Error' });
    await settle();
    return request.request;
  };
  const show = async <T>(component: Type<T>, inputs: Record<string, unknown> = {}) => {
    const fixture = TestBed.createComponent(component);
    for (const [name, value] of Object.entries(inputs)) fixture.componentRef.setInput(name, value);
    document.body.appendChild(fixture.nativeElement);
    await settle();
    return fixture.nativeElement as HTMLElement;
  };
  const text = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, ' ').trim() ?? '';
  const click = async (element: Element | null | undefined) => {
    (element as HTMLElement).click();
    await settle();
  };
  const type = async (input: Element | null | undefined, value: string) => {
    const field = input as HTMLInputElement;
    field.value = value;
    field.dispatchEvent(new Event('input'));
    await settle();
  };
  const dialog = () => document.querySelector<HTMLElement>('mat-dialog-container')!;
  return { http, settle, next, answer, show, text, click, type, dialog };
}

const refused = (status: number, code: string, errors: object[] = []) => ({ type: `urn:mlbpp:problem:${code}`, title: code, status, code, errors });

afterEach(() => {
  vi.restoreAllMocks();
  TestBed.inject(HttpTestingController, null, { optional: true })?.verify();
  document.body.innerHTML = '';
});

describe('OrganizationsTab', () => {
  it('lists the organizations with their quotas, page by page, and searches them', async () => {
    const { http, answer, show, text, click, type, settle, next } = setup();
    const page = await show(OrganizationsTab);
    expect(page.querySelector('mat-progress-bar')).not.toBeNull();
    const first = await answer('GET', LIST, { items: [ACME], nextCursor: 'c1' });
    expect(first.params.toString()).toBe('limit=50');
    expect(Array.from(page.querySelectorAll('td')).map(text)).toEqual([
      'Acme Industriehttps://acme.planner.example', 'Active', '2.5 GB', '900', 'Nov 10, 2026',
    ]);
    expect(page.querySelector('td a')?.getAttribute('href')).toBe('/platform/organizations/t1');

    await click(page.querySelector('.more'));
    const second = await answer('GET', LIST, { items: [GLOBEX], nextCursor: null });
    expect(second.params.get('cursor')).toBe('c1');
    expect(Array.from(page.querySelectorAll('td .name')).map(text)).toEqual(['Acme Industrie', 'Globex']);
    expect(Array.from(page.querySelectorAll('tr:last-child td')).slice(2, 4).map(text)).toEqual(['Unlimited', 'Default']);
    expect(page.querySelector('.more')).toBeNull();
    expect(await axeViolations(page)).toEqual([]);

    await type(page.querySelector('input[type=search]'), ' nobody ');
    await settle(100);
    const search = await next('GET', LIST);
    expect([search.request.params.get('q'), search.request.params.get('cursor')]).toEqual(['nobody', null]);
    search.flush({ items: [], nextCursor: null });
    await settle();
    expect(text(page.querySelector('ui-empty-state'))).toContain('No organization found');
    http.expectNone(LIST);
  });

  it('follows an organization being deleted until it is gone, and tells a failure', async () => {
    let poll = () => undefined as void;
    const real = globalThis.setInterval;
    vi.spyOn(globalThis, 'setInterval').mockImplementation(((run: () => void, ms?: number) => {
      if (ms !== ORGANIZATIONS_POLL_MS) return real(run, ms);
      poll = run;
      return 0;
    }) as typeof setInterval);
    const { http, answer, show, text, settle } = setup();
    const page = await show(OrganizationsTab);
    await answer('GET', LIST, { items: [ACME, { ...GLOBEX, status: 'deleting' }], nextCursor: null });
    expect(text(page.querySelector('tr:last-child app-organization-status-chip'))).toBe('Deletion in progress');
    poll();
    await answer('GET', LIST, { items: [ACME], nextCursor: null });
    expect(page.querySelectorAll('td .name').length).toBe(1);
    // Nothing being deleted: nothing read again.
    poll();
    await settle();
    http.expectNone(LIST);
  });

  it('tells why the list cannot be read, and retries', async () => {
    const { answer, show, click } = setup();
    const page = await show(OrganizationsTab);
    await answer('GET', LIST, refused(500, 'internal'), 500);
    await click(page.querySelector('ui-error-state button'));
    await answer('GET', LIST, { items: [ACME], nextCursor: null });
    expect(page.querySelectorAll('td .name').length).toBe(1);
  });
});

describe('OrganizationPage', () => {
  /** The page of `organization`, the session being on `current`. */
  async function open(organization: PlatformTenant, current = 'other') {
    const tools = setup();
    const page = await tools.show(OrganizationPage, { id: organization.id });
    await tools.answer('GET', '/api/v1/tenant', { id: current, slug: 'x', name: 'X', defaultLocale: 'en', timeZone: 'UTC' });
    await tools.answer('GET', `${LIST}/${organization.id}`, organization);
    if (organization.status === 'active') {
      await tools.answer('GET', `${LIST}/${organization.id}/first-admin`, { hasAdmin: true, invitation: null });
      await tools.answer('GET', `${LIST}/${organization.id}/exports`, { items: [] });
    }
    const input = (name: string) => page.querySelector<HTMLInputElement>(`[formControlName=${name}]`)!;
    const submit = () => tools.click(page.querySelector('button[type=submit]'));
    return { ...tools, page, input, submit };
  }

  it('creates an organization, its identifier suggested from its name, then opens it', async () => {
    const { answer, show, text, click, type, settle } = setup();
    const page = await show(OrganizationPage);
    await answer('GET', '/api/v1/tenant', { id: 'other' });
    const submit = () => click(page.querySelector('button[type=submit]'));
    const input = (name: string) => page.querySelector<HTMLInputElement>(`[formControlName=${name}]`);
    expect(text(page.querySelector('h1'))).toBe('New organization');
    expect(page.querySelector('app-export-tab')).toBeNull();
    // Nothing is sent without a name.
    await submit();
    expect(page.querySelectorAll('mat-error').length).toBe(2);

    await type(input('name'), 'Société Générale d’Été');
    expect(input('slug')?.value).toBe('societe-generale-d-ete');
    await type(input('slug'), 'Bad Slug');
    expect(text(page.querySelector('mat-error'))).toContain('Lower case letters');
    await type(input('slug'), 'sge');
    await type(input('name'), 'SGE');
    expect(input('slug')?.value).toBe('sge');
    await type(input('storage'), '1.5');
    expect(await axeViolations(page)).toEqual([]);

    await submit();
    const taken = await answer('POST', LIST, refused(409, 'tenant.slug_taken', [{ field: 'slug', code: 'taken' }]), 409);
    expect(text(page.querySelector('[role=alert]'))).toBe('Another organization already uses this identifier.');
    expect(text(page.querySelector('mat-error'))).toBe('This value is already used.');
    await type(input('slug'), 'sge2');
    const navigate = vi.spyOn(TestBed.inject(Router), 'navigate');
    await submit();
    const created = await answer('POST', LIST, { ...ACME, id: 't9' }, 201);
    expect(created.body).toEqual({
      slug: 'sge2',
      name: 'SGE',
      defaultLocale: 'fr',
      timeZone: 'Europe/Paris',
      defaultCapacityMinutes: [420, 420, 420, 420, 420, 0, 0],
      overloadTolerancePercent: 0,
      overloadMode: 'blocking',
      storageQuotaBytes: 1_500_000_000,
      apiRateLimitPerMinute: null,
    });
    expect(created.headers.get('Idempotency-Key')).toBeTruthy();
    expect(taken.headers.get('Idempotency-Key')).toBeTruthy();
    expect(navigate).toHaveBeenCalledWith(['/platform/organizations', 't9'], { replaceUrl: true });
    await settle();
  });

  it('changes the settings and quotas of an organization, not its identifier', async () => {
    const { answer, page, input, submit, text, type } = await open(ACME);
    expect(text(page.querySelector('h1'))).toBe('Acme Industrie');
    expect(page.querySelector('[formControlName=slug]')).toBeNull();
    expect(text(page.querySelector('.address'))).toContain('https://acme.planner.example');
    expect([input('storage').value, input('rate').value, input('tolerance').value]).toEqual(['2.5', '900', '10']);
    expect(page.querySelector<HTMLButtonElement>('button[type=submit]')?.disabled).toBe(true);
    expect(await axeViolations(page)).toEqual([]);

    await type(input('rate'), '');
    await type(input('storage'), '10');
    await submit();
    const changed = {
      name: ACME.name,
      defaultLocale: ACME.defaultLocale,
      timeZone: ACME.timeZone,
      defaultCapacityMinutes: ACME.defaultCapacityMinutes,
      overloadTolerancePercent: ACME.overloadTolerancePercent,
      overloadMode: ACME.overloadMode,
      storageQuotaBytes: 10_000_000_000,
      apiRateLimitPerMinute: null,
    };
    const sent = await answer('PUT', `${LIST}/t1`, { ...ACME, ...changed, version: 4 });
    expect(sent.body).toEqual(changed);
    expect(sent.headers.get('If-Match')).toBe('"3"');
    expect(text(page.querySelector('.message[role=status]'))).toBe('The organization was saved.');

    // Changed meanwhile by someone else.
    await type(input('rate'), '50');
    await submit();
    const stale = await answer('PUT', `${LIST}/t1`, refused(412, 'precondition_failed'), 412);
    expect(stale.headers.get('If-Match')).toBe('"4"');
    expect(page.querySelector('.message[role=alert]')).not.toBeNull();
  });

  it('deletes an organization once its name is typed, and tells it is under way', async () => {
    const { answer, http, page, text, click, type, dialog } = await open(ACME);
    await click(page.querySelector('button.delete'));
    expect(text(dialog().querySelector('h2'))).toBe('Delete Acme Industrie?');
    expect(dialog().querySelectorAll('.consequences li').length).toBe(4);
    expect(await axeViolations(dialog())).toEqual([]);
    for (const typed of ['', 'acme']) {
      await type(dialog().querySelector('input'), typed);
      await click(dialog().querySelector('button.confirm'));
      http.expectNone(`${LIST}/t1`);
    }
    expect(text(dialog().querySelector('mat-error'))).toBe('This is not the name of the organization.');
    await type(dialog().querySelector('input'), 'Acme Industrie');
    await click(dialog().querySelector('button.confirm'));
    const sent = await answer('DELETE', `${LIST}/t1`, { ...ACME, status: 'deleting', version: 4 }, 202);
    expect([sent.params.get('confirm'), sent.headers.get('If-Match')]).toEqual(['acme', '"3"']);
    expect(text(page.querySelector('app-organization-status-chip'))).toBe('Deletion in progress');
    expect(text(page.querySelector('.message'))).toContain('being deleted');
    // Nothing left to change, export or delete.
    expect(page.querySelector('button[type=submit], button.delete, app-export-tab')).toBeNull();
    expect(page.querySelector<HTMLInputElement>('[formControlName=name]')?.disabled).toBe(true);
  });

  it('exports an organization, and does not offer to delete the one of the session', async () => {
    const { answer, page, text, click } = await open(ACME, 't1');
    expect(page.querySelector('button.delete')).toBeNull();
    expect(text(page.querySelector('[aria-labelledby=organization-delete]'))).toContain('signed in to');
    await click(page.querySelector('app-export-tab button'));
    const queued = { id: 'e1', status: 'queued', byPlatform: true, createdAt: '2027-01-05T09:30:00Z', sizeBytes: null };
    await answer('POST', `${LIST}/t1/exports`, queued, 202);
    await answer('GET', `${LIST}/t1/exports`, { items: [queued] });
    expect(text(page.querySelector('app-export-tab [role=status]'))).toContain('being prepared');
  });
});

describe('FirstAdminCard', () => {
  const PATH = `${LIST}/t1/first-admin`;
  const invited = (email: string, status: 'pending' | 'expired' = 'pending') => ({
    hasAdmin: false,
    invitation: { email, status, expiresAt: '2027-01-08T09:30:00Z' },
  });

  async function open(first: object) {
    const tools = setup();
    const page = await tools.show(FirstAdminCard, { organizationId: 't1' });
    await tools.answer('GET', PATH, first);
    const email = () => page.querySelector<HTMLInputElement>('input[type=email]')!;
    const send = () => tools.click(page.querySelector('button.send'));
    return { ...tools, page, email, send };
  }

  it('invites the first admin by email, then again at another address', async () => {
    const { http, answer, page, email, send, text, type } = await open({ hasAdmin: false, invitation: null });
    expect(text(page.querySelector('button.send'))).toBe('Send the invitation');
    for (const wrong of ['', 'lucas']) {
      await type(email(), wrong);
      await send();
      expect(text(page.querySelector('mat-error'))).toBe('Enter a valid email address.');
      http.expectNone(PATH);
    }
    expect(await axeViolations(page)).toEqual([]);

    await type(email(), ' lucsa@acme.example ');
    await send();
    const sent = await answer('POST', PATH, invited('lucsa@acme.example'));
    expect(sent.body).toEqual({ email: 'lucsa@acme.example' });
    expect(text(page.querySelector('[role=status]'))).toBe('The invitation was sent to lucsa@acme.example.');
    expect(text(page.querySelector('.invited'))).toContain('lucsa@acme.example was invited. The link works until Jan 8, 2027');
    expect(email().value).toBe('lucsa@acme.example');
    expect(text(page.querySelector('button.send'))).toBe('Send a new invitation');
    expect(await axeViolations(page)).toEqual([]);

    await type(email(), 'lucas@acme.example');
    await send();
    await answer('POST', PATH, invited('lucas@acme.example'));
    expect(text(page.querySelector('.invited'))).toContain('lucas@acme.example was invited');
  });

  it('tells an expired invitation, and why an address is refused', async () => {
    const { answer, page, send, text } = await open(invited('lucas@acme.example', 'expired'));
    expect(text(page.querySelector('.invited.expired'))).toContain('The invitation of lucas@acme.example expired on');
    await send();
    await answer('POST', PATH, refused(409, 'invitation.already_member'), 409);
    expect(text(page.querySelector('[role=alert]'))).toBe('This email already belongs to a member of the organization.');
    expect(page.querySelector('form')).not.toBeNull();
  });

  it('leaves an organization with an admin to its admins', async () => {
    const { page } = await open({ hasAdmin: true, invitation: null });
    expect(page.querySelector('form, h2')).toBeNull();
  });

  it('goes once someone became the admin meanwhile', async () => {
    const { answer, page, send, text } = await open(invited('lucas@acme.example'));
    await send();
    await answer('POST', PATH, refused(409, 'tenant.has_admin'), 409);
    await answer('GET', PATH, { hasAdmin: true, invitation: null });
    expect(page.querySelector('form')).toBeNull();
    expect(text(page.querySelector('[role=alert]'))).toBe('This organization has an admin, who manages its members.');
  });

  it('retries when it cannot be read', async () => {
    const tools = setup();
    const page = await tools.show(FirstAdminCard, { organizationId: 't1' });
    await tools.answer('GET', PATH, refused(500, 'internal'), 500);
    await tools.click(page.querySelector('ui-error-state button'));
    await tools.answer('GET', PATH, { hasAdmin: false, invitation: null });
    expect(page.querySelector('form')).not.toBeNull();
  });
});

describe('AccountsTab', () => {
  async function find(account: object, status = 200) {
    const tools = setup();
    const page = await tools.show(AccountsTab);
    await tools.type(page.querySelector('input'), ' lucas.bernard@acme.example ');
    await tools.click(page.querySelector('button.find'));
    const sent = await tools.answer('POST', '/api/v1/platform/accounts/lookup', account, status);
    return { ...tools, page, sent };
  }

  it('finds an account, tells what its erasure does, and erases it once its email is typed', async () => {
    const { answer, page, sent, text, click, type, dialog } = await find(ACCOUNT);
    expect(sent.body).toEqual({ email: 'lucas.bernard@acme.example' });
    expect(text(page.querySelector('.tenants'))).toContain('Acme Industrie');
    expect(page.querySelectorAll('.tenants li').length).toBe(2);
    expect(await axeViolations(page)).toEqual([]);

    await click(page.querySelector('button.erase'));
    expect(text(dialog())).toContain('Deleted user #N');
    expect(await axeViolations(dialog())).toEqual([]);
    await type(dialog().querySelector('input'), 'someone@else.example');
    await click(dialog().querySelector('button.confirm'));
    expect(text(dialog().querySelector('mat-error'))).toBe('This is not the email of the account.');
    await type(dialog().querySelector('input'), 'Lucas.Bernard@acme.example');
    await click(dialog().querySelector('input[type=checkbox]'));
    await click(dialog().querySelector('button.confirm'));
    const erasure = await answer('POST', '/api/v1/platform/accounts/a1/erasure', null, 204);
    expect(erasure.body).toEqual({ purgeComments: true });
    expect(text(page.querySelector('[role=status]'))).toBe('The account was erased.');
    expect(page.querySelector('.block')).toBeNull();
  });

  it('says why an account cannot be erased', async () => {
    const { page, text } = await find({ ...ACCOUNT, tenants: [{ ...ACCOUNT.tenants[0], tenantRole: 'tenant_admin', lastAdmin: true }] });
    expect(text(page.querySelector('.refusal'))).toContain('only active admin of an organization');
    expect(page.querySelector('button.erase')).toBeNull();
  });

  it('says a platform admin cannot be erased', async () => {
    const { page, text } = await find({ ...ACCOUNT, platformAdmin: true });
    expect(text(page.querySelector('.refusal'))).toContain('administers the platform');
  });

  it('says no account has this email, and asks for a valid one', async () => {
    const { http, page, text, click, type } = await find(refused(404, 'not_found'), 404);
    expect(text(page.querySelector('[role=alert]'))).toBe('No account has this email.');
    await type(page.querySelector('input'), 'lucas');
    await click(page.querySelector('button.find'));
    expect(text(page.querySelector('mat-error'))).toBe('Enter a valid email address.');
    http.expectNone('/api/v1/platform/accounts/lookup');
  });
});

describe('platform helpers', () => {
  it('let the platform super admins in only', () => {
    for (const [session, allowed] of [
      [{ platformAdmin: true }, true],
      [{ platformAdmin: false }, false],
      [null, false],
    ] as const) {
      TestBed.resetTestingModule();
      TestBed.configureTestingModule({
        providers: [provideRouter([]), provideApi(), provideHttpClientTesting(), { provide: AuthService, useValue: { session: () => session } }],
      });
      const result = TestBed.runInInjectionContext(() => platformAdminGuard({} as ActivatedRouteSnapshot, {} as RouterStateSnapshot));
      if (allowed) expect(result).toBe(true);
      else expect((result as UrlTree).toString()).toBe('/');
    }
  });

  it('convert storage quotas both ways', () => {
    expect([quotaInGigabytes(null), quotaInGigabytes(2_500_000_000)]).toEqual([null, 2.5]);
    expect([quotaInBytes(null), quotaInBytes(0.001)]).toEqual([null, 1_000_000]);
    expect(quotaInBytes(quotaInGigabytes(1_234_567_891))).toBe(1_234_567_891);
  });
});
