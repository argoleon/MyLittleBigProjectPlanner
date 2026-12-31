/**
 * Tests of the home page (L18-US03), the API mocked at the HTTP level and
 * the real translations: loading, no dashboard chosen (with and without
 * dashboards to choose from), one chosen in the selector, one created with
 * the member's tickets in one step, the chosen one shown read only, a
 * gadget failing while the others work, refusals, the changes made
 * elsewhere, accessibility.
 */
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { Subject } from 'rxjs';
import { Dashboard, DashboardList, Gadget, Realtime, RealtimeEvent, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { REFRESH_DELAY_MS } from '../dashboards/gadget-refresh';
import { HomePage, RELOAD_DELAY_MS } from './home-page';

const LIST: DashboardList = {
  items: [
    { id: 'd1', name: 'Platform steering', owner: null, mine: true, access: 'owner', shared: false, version: 3 },
    { id: 'd2', name: 'Support', owner: { accountId: 'lb', displayName: 'Lucas Bernard' }, mine: false, access: 'viewer', shared: true, version: 1 },
  ],
  openingId: 'd1',
  homeId: null,
};
const NONE: DashboardList = { items: [], openingId: null, homeId: null };

const gadget = (id: string, query: string): Gadget => ({ id, kind: 'my_tickets', title: null, width: 2, height: 2, settings: {}, query }) as unknown as Gadget;

const dashboard = (id: string, gadgets: Gadget[]): Dashboard =>
  ({
    id,
    name: 'Platform steering',
    owner: null,
    mine: true,
    access: 'owner',
    canEdit: true,
    canShare: true,
    canDelete: true,
    shares: [],
    gadgets,
    version: 1,
  }) as unknown as Dashboard;

const tickets = (key: string) => ({
  items: [{ id: 'i1', key, summary: 'Directory runbook', status: { key: 'todo', label: 'To do', category: 'todo' } }],
  nextCursor: null,
  total: 1,
});

describe('HomePage', () => {
  async function open() {
    const told = new Subject<RealtimeEvent>();
    TestBed.configureTestingModule({
      providers: [
        { provide: Realtime, useValue: { events: told } },
        provideRouter([]),
        provideApi(),
        provideHttpClientTesting(),
        provideI18nTesting(),
        provideMaterialDefaults(),
      ],
    });
    const http = TestBed.inject(HttpTestingController);
    const fixture = TestBed.createComponent(HomePage);
    document.body.appendChild(fixture.nativeElement);
    const page = fixture.nativeElement as HTMLElement;
    const settle = async () => {
      for (let i = 0; i < 4; i++) {
        await new Promise((resolve) => setTimeout(resolve, 20));
        TestBed.tick();
      }
    };
    const next = async (method: string, url: string): Promise<TestRequest> => {
      for (let i = 0; i < 50; i++) {
        const [request] = http.match((r) => r.method === method && r.url === url);
        if (request) return request;
        await new Promise((resolve) => setTimeout(resolve, 20));
        TestBed.tick();
      }
      throw new Error(`no ${method} ${url}`);
    };
    const answer = async (method: string, url: string, body: object | null) => {
      const request = await next(method, url);
      request.flush(body, body === null ? { status: 204, statusText: 'No Content' } : {});
      await settle();
      return request;
    };
    const refuse = async (method: string, url: string, status: number, code: string) => {
      const request = await next(method, url);
      request.flush({ code, status, title: code }, { status, statusText: code, headers: { 'content-type': 'application/problem+json' } });
      await settle();
      return request;
    };
    const text = (selector: string) => page.querySelector(selector)?.textContent?.replace(/\s+/g, ' ').trim();
    const click = async (element: Element | null | undefined) => {
      (element as HTMLElement).click();
      await settle();
    };
    await settle();
    return { http, page, settle, next, answer, refuse, text, click, told };
  }

  afterEach(() => {
    TestBed.inject(HttpTestingController).verify();
    document.body.innerHTML = '';
  });

  it('tells it is loading, then creates the home page of a member without dashboard, with their tickets', async () => {
    const { page, answer, text, click } = await open();
    expect(text('h1')).toBe('Home');
    expect(page.querySelector('ui-loading-state')).not.toBeNull();
    await answer('GET', '/api/v1/dashboards', NONE);
    expect(text('ui-empty-state [role="heading"]')).toBe('Choose your home page');
    expect(page.querySelector('mat-select')).toBeNull();
    expect(await axeViolations(page)).toEqual([]);

    await click(page.querySelector('button.create'));
    const created = await answer('POST', '/api/v1/dashboards', dashboard('d9', []));
    expect(created.request.body).toEqual({ name: 'My home page' });
    expect(created.request.headers.get('Idempotency-Key')).toBeTruthy();
    expect((await answer('PUT', '/api/v1/dashboards/home', null)).request.body).toEqual({ dashboardId: 'd9' });
    const mine = dashboard('d9', [gadget('g1', 'assignee = me')]);
    const added = await answer('POST', '/api/v1/dashboards/d9/gadgets', mine);
    expect([added.request.headers.get('If-Match'), added.request.body]).toEqual(['"1"', { kind: 'my_tickets' }]);
    await answer('GET', '/api/v1/dashboards', { ...LIST, items: [{ ...LIST.items[0], id: 'd9' }], homeId: 'd9' });
    await answer('GET', '/api/v1/dashboards/d9', mine);
    await answer('POST', '/api/v1/search', tickets('PLAT-176'));
    expect(page.querySelector('.ticket a')?.getAttribute('href')).toBe('/issues/PLAT-176');
  });

  it('tells a creation that fails, and tries again as the same one', async () => {
    const { page, answer, refuse, text, click } = await open();
    await answer('GET', '/api/v1/dashboards', NONE);
    await click(page.querySelector('button.create'));
    const refused = await refuse('POST', '/api/v1/dashboards', 403, 'forbidden');
    await answer('GET', '/api/v1/dashboards', NONE);
    expect(text('.notice[role="alert"]')).toBe('You are not allowed to do this.');
    await click(page.querySelector('button.create'));
    expect(page.querySelector('.notice')).toBeNull();
    const again = await refuse('POST', '/api/v1/dashboards', 403, 'forbidden');
    expect(again.request.headers.get('Idempotency-Key')).toBe(refused.request.headers.get('Idempotency-Key'));
    await answer('GET', '/api/v1/dashboards', NONE);
  });

  it('shows the dashboard chosen in the selector, read only, a gadget failing alone', async () => {
    const { http, page, answer, settle, text, click } = await open();
    await answer('GET', '/api/v1/dashboards', LIST);
    expect(text('ui-empty-state .message')).toContain('Choose one of your dashboards above');
    await click(page.querySelector('mat-select .mat-mdc-select-trigger'));
    const options = Array.from(document.querySelectorAll('mat-option'));
    expect(options.map((o) => o.textContent?.trim())).toEqual(['None', 'Platform steering', 'Support']);
    await click(options[1]);
    expect((await answer('PUT', '/api/v1/dashboards/home', null)).request.body).toEqual({ dashboardId: 'd1' });
    await answer('GET', '/api/v1/dashboards', { ...LIST, homeId: 'd1' });
    await answer('GET', '/api/v1/dashboards/d1', dashboard('d1', [gadget('g1', 'a'), gadget('g2', 'b')]));
    const searches = http.match('/api/v1/search');
    expect(searches.length).toBe(2);
    searches[0].flush({ code: 'internal', status: 500, title: 'internal' }, { status: 500, statusText: 'Error' });
    searches[1].flush(tickets('PLAT-176'));
    await settle();
    expect(page.querySelectorAll('.gadget').length).toBe(2);
    expect(page.querySelectorAll('.gadget ui-error-state').length).toBe(1);
    expect(text('.ticket a')).toBe('PLAT-176');
    // Changed on its own page.
    expect(page.querySelector('.gadget-menu')).toBeNull();
    expect(page.querySelector('a.open')?.getAttribute('href')).toBe('/dashboards/d1');
    expect(await axeViolations(page)).toEqual([]);
  });

  it('goes back to the dashboard shown when another choice is refused', async () => {
    const { page, answer, refuse, text, click } = await open();
    await answer('GET', '/api/v1/dashboards', { ...LIST, homeId: 'd1' });
    await answer('GET', '/api/v1/dashboards/d1', dashboard('d1', []));
    expect(text('ui-empty-state .message')).toBe('Open the dashboard to add gadgets to it.');
    await click(page.querySelector('mat-select .mat-mdc-select-trigger'));
    await click(document.querySelectorAll('mat-option')[2]);
    await refuse('PUT', '/api/v1/dashboards/home', 404, 'not_found');
    await answer('GET', '/api/v1/dashboards', { ...LIST, homeId: 'd1' });
    expect(page.querySelector('.notice[role="alert"]')).not.toBeNull();
    expect(text('mat-select .mat-mdc-select-value')).toBe('Platform steering');
  });

  it('tells what fails to load, and retries', async () => {
    const { page, answer, refuse, click } = await open();
    await refuse('GET', '/api/v1/dashboards', 500, 'internal');
    await click(page.querySelector('ui-error-state button'));
    await answer('GET', '/api/v1/dashboards', { ...LIST, homeId: 'd1' });
    await refuse('GET', '/api/v1/dashboards/d1', 500, 'internal');
    await click(page.querySelector('ui-error-state button'));
    await answer('GET', '/api/v1/dashboards', { ...LIST, homeId: 'd1' });
    await answer('GET', '/api/v1/dashboards/d1', dashboard('d1', []));
    expect(page.querySelector('ui-error-state')).toBeNull();
  });

  it('follows what changes elsewhere: tickets, then its share revoked', async () => {
    const { page, http, answer, refuse, text, told, settle } = await open();
    const wait = async (ms: number) => {
      await new Promise((resolve) => setTimeout(resolve, ms));
      await settle();
    };
    await answer('GET', '/api/v1/dashboards', { ...LIST, homeId: 'd1' });
    await answer('GET', '/api/v1/dashboards/d1', dashboard('d1', [gadget('g1', 'a')]));
    await answer('POST', '/api/v1/search', tickets('PLAT-176'));

    told.next({ type: 'issue', signal: {} as never });
    await wait(REFRESH_DELAY_MS);
    await answer('POST', '/api/v1/search', tickets('PLAT-9'));
    expect(text('.ticket a')).toBe('PLAT-9');
    expect(http.match((r) => r.url.startsWith('/api/v1/dashboards'))).toEqual([]);

    told.next({ type: 'dashboard', dashboardId: 'd1', kind: 'dashboard.shared' });
    await wait(RELOAD_DELAY_MS);
    // Shown as it was meanwhile.
    expect(text('.ticket a')).toBe('PLAT-9');
    await refuse('GET', '/api/v1/dashboards/d1', 404, 'not_found');
    await answer('GET', '/api/v1/dashboards', LIST);
    expect(text('ui-empty-state [role="heading"]')).toBe('Choose your home page');
    expect(page.querySelector('ui-error-state')).toBeNull();
  }, 15_000);
});
