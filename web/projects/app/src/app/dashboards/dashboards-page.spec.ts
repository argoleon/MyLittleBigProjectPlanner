/**
 * Tests of the dashboards page (L14-US01), the API mocked at the HTTP level
 * and the real translations: none yet and the first one created; the one
 * to open first, recorded as viewed; gadgets moved and resized from the
 * keyboard, saved one write after another with the version each returns;
 * a stale write warned of instead of overwriting; gadgets added from the
 * catalog and removed; a dashboard not found; accessibility.
 *
 * L14-US02: a gadget fed by a query added with its settings, an invalid
 * query refused in the dialog and nothing saved; its settings changed from
 * its menu; gadgets read again once a burst of real-time ticket events has
 * ended, without reloading the page.
 *
 * L14-US04: a viewer sees no edit control and whose dashboard it is; the
 * selector lists shared dashboards apart; the Share dialog's changes go
 * through the page's queue; a dashboard changed elsewhere is read again,
 * one no longer shared says it is no longer available.
 */
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { MatDialog } from '@angular/material/dialog';
import { Router, provideRouter } from '@angular/router';
import { Dashboard, DashboardList, DashboardShare, EVENT_SOURCE, EventSourceLike, Gadget, Realtime, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { DashboardsPage, RELOAD_DELAY_MS } from './dashboards-page';
import { REFRESH_DELAY_MS } from './gadget-refresh';

const QUERY = 'assignee = currentUser() AND statusCategory != done ORDER BY priority DESC, updated DESC';

function gadget(id: string, width = 2, height = 2, title: string | null = null): Gadget {
  return { id, kind: 'my_tickets', title, width, height, settings: {}, query: QUERY, filter: null, filterUnavailable: false, board: null, boardUnavailable: false, team: null, teamUnavailable: false };
}

function dashboard(gadgets: Gadget[], version = 3, overrides: Partial<Dashboard> = {}): Dashboard {
  return {
    id: 'd1',
    name: 'Platform steering',
    owner: { accountId: 'me', displayName: 'Lucas Bernard' },
    mine: true,
    access: 'owner',
    canEdit: true,
    canShare: true,
    canDelete: true,
    shares: [],
    gadgets,
    version,
    ...overrides,
  };
}

/** A stream of real-time events the test drives. */
class FakeSource implements EventSourceLike {
  readyState = 1;
  onerror: ((event: Event) => unknown) | null = null;
  onopen: ((event: Event) => unknown) | null = null;
  private readonly listeners = new Map<string, ((event: MessageEvent) => void)[]>();

  addEventListener(type: string, listener: (event: MessageEvent) => void): void {
    this.listeners.set(type, [...(this.listeners.get(type) ?? []), listener]);
  }

  close(): void {
    this.readyState = 2;
  }

  emit(type: string, data: object = {}): void {
    for (const listener of this.listeners.get(type) ?? []) listener(new MessageEvent(type, { data: JSON.stringify(data) }));
  }
}

const LIST: DashboardList = {
  items: [
    { id: 'd2', name: 'Alpha', owner: null, mine: true, access: 'owner', shared: false, version: 1 },
    { id: 'd1', name: 'Platform steering', owner: null, mine: true, access: 'owner', shared: false, version: 3 },
  ],
  openingId: 'd1',
  homeId: null,
};

/** An arrow key on a closed select, as a keyboard sends it. */
function arrowUp(element: Element): void {
  const event = new KeyboardEvent('keydown', { key: 'ArrowUp', bubbles: true, cancelable: true });
  Object.defineProperty(event, 'keyCode', { get: () => 38 });
  element.dispatchEvent(event);
}

describe('the dashboards page', () => {
  async function settle(): Promise<void> {
    for (let i = 0; i < 4; i++) {
      await new Promise((resolve) => setTimeout(resolve, 20));
      TestBed.tick();
    }
  }

  async function next(http: HttpTestingController, match: (r: TestRequest['request']) => boolean): Promise<TestRequest> {
    for (let i = 0; i < 50; i++) {
      const [request] = http.match(match);
      if (request) return request;
      await new Promise((resolve) => setTimeout(resolve, 20));
      TestBed.tick();
    }
    throw new Error('no such request');
  }

  /** Answers every search of the "My tickets" gadgets with one ticket. */
  function answerSearches(http: HttpTestingController): void {
    for (const search of http.match((r) => r.url === '/api/v1/search')) {
      search.flush({
        items: [{ id: 'i1', key: 'PLAT-176', summary: 'Directory runbook', status: { key: 'todo', label: 'To do', category: 'todo' } }],
        nextCursor: null,
        total: 1,
      });
    }
  }

  async function open(options: { list?: DashboardList; shown?: Dashboard | null; id?: string; source?: FakeSource } = {}) {
    const source = options.source;
    TestBed.configureTestingModule({
      providers: [
        provideRouter([]),
        provideApi(),
        provideHttpClientTesting(),
        provideI18nTesting(),
        provideMaterialDefaults(),
        ...(source ? [{ provide: EVENT_SOURCE, useValue: () => source }] : []),
      ],
    });
    if (source) TestBed.inject(Realtime).start();
    const http = TestBed.inject(HttpTestingController);
    const navigate = vi.spyOn(TestBed.inject(Router), 'navigate').mockResolvedValue(true);
    const fixture = TestBed.createComponent(DashboardsPage);
    if (options.id) fixture.componentRef.setInput('id', options.id);
    document.body.appendChild(fixture.nativeElement);
    await settle();
    (await next(http, (r) => r.url === '/api/v1/dashboards' && r.method === 'GET')).flush(options.list ?? LIST);
    await settle();
    if (options.shown !== undefined) {
      const id = options.id ?? (options.list ?? LIST).openingId;
      const read = await next(http, (r) => r.url === `/api/v1/dashboards/${id}` && r.method === 'GET');
      if (options.shown) read.flush(options.shown);
      else read.flush({ code: 'not_found', status: 404, title: 'Not found' }, { status: 404, statusText: 'Not found' });
      await settle();
      answerSearches(http);
      await settle();
    }
    const page = () => fixture.nativeElement as HTMLElement;
    const texts = (selector: string, root: ParentNode = page()) =>
      Array.from(root.querySelectorAll(selector)).map((e) => e.textContent?.replace(/\s+/g, ' ').trim());
    const click = async (element: Element | null) => {
      expect(element).not.toBeNull();
      (element as HTMLElement).click();
      await settle();
    };
    /** Opens the menu of gadget `index` and clicks its item `selector`. */
    const gadgetAction = async (index: number, selector: string) => {
      await click(page().querySelectorAll('.gadget-menu')[index]);
      await click(document.querySelector(`.mat-mdc-menu-panel ${selector}`));
    };
    return { http, page, texts, click, gadgetAction, navigate, settle };
  }

  afterEach(() => {
    TestBed.inject(MatDialog).closeAll();
    TestBed.inject(HttpTestingController).match(() => true);
  });

  it('says when there is no dashboard yet and opens the first one created', async () => {
    const { http, page, click, navigate } = await open({ list: { items: [], openingId: null, homeId: null } });
    expect(page().querySelector('h1')?.textContent).toBe('Dashboards');
    expect(page().querySelector('ui-empty-state')?.textContent).toContain('No dashboard yet');
    expect(page().querySelector('.selector')).toBeNull();
    await click(page().querySelector('button.create-first'));
    const input = document.querySelector<HTMLInputElement>('mat-dialog-container input')!;
    input.value = '  Platform steering ';
    input.dispatchEvent(new Event('input'));
    await click(document.querySelector('mat-dialog-container button[type="submit"]'));
    const created = await next(http, (r) => r.url === '/api/v1/dashboards' && r.method === 'POST');
    expect(created.request.body).toEqual({ name: 'Platform steering' });
    expect(created.request.headers.get('Idempotency-Key')).toBeTruthy();
    created.flush(dashboard([], 1));
    await new Promise((resolve) => setTimeout(resolve, 300));
    TestBed.tick();
    expect(navigate).toHaveBeenCalledWith(['/dashboards', 'd1']);
    (await next(http, (r) => r.url === '/api/v1/dashboards' && r.method === 'GET')).flush(LIST);
  });

  it('opens the dashboard to open first, records it as viewed and shows its gadgets', async () => {
    const { http, page, texts } = await open({ shown: dashboard([gadget('g1'), gadget('g2', 4, 1, 'Urgent')]) });
    const viewed = await next(http, (r) => r.url === '/api/v1/dashboards/last-viewed');
    expect(viewed.request.method).toBe('PUT');
    expect(viewed.request.body).toEqual({ dashboardId: 'd1' });
    viewed.flush(null, { status: 204, statusText: 'No Content' });
    expect(page().querySelector('mat-select')?.textContent).toContain('Platform steering');
    expect(texts('.gadget .title')).toEqual(['My tickets', 'Urgent']);
    expect(texts('.gadget .ticket .key')).toEqual(['PLAT-176', 'PLAT-176']);
    expect(page().querySelector('.gadget .all')?.getAttribute('href')).toContain('/search?q=');
    const second = page().querySelectorAll<HTMLElement>('.gadget')[1];
    expect([second.style.getPropertyValue('--width'), second.style.getPropertyValue('--height')]).toEqual(['4', '1']);
    expect(await axeViolations(page())).toEqual([]);
  });

  it('moves and resizes gadgets from the keyboard, one save after another', async () => {
    const { http, page, texts, gadgetAction } = await open({ shown: dashboard([gadget('g1'), gadget('g2'), gadget('g3')]) });
    await gadgetAction(0, '.move-later');
    // Shown at once, before it is saved.
    expect(page().querySelectorAll('.gadget')[1].getAttribute('data-gadget')).toBe('g1');
    await gadgetAction(1, '.wider');
    const first = await next(http, (r) => r.url === '/api/v1/dashboards/d1' && r.method === 'PUT');
    expect(first.request.headers.get('If-Match')).toBe('"3"');
    // The first save sends the layout shown when it starts.
    expect(http.match((r) => r.url === '/api/v1/dashboards/d1' && r.method === 'PUT')).toEqual([]);
    const sentFirst = first.request.body as { name: string; gadgets: { id: string }[] };
    expect(sentFirst.name).toBe('Platform steering');
    expect(sentFirst.gadgets.map((g) => g.id)).toEqual(['g2', 'g1', 'g3']);
    first.flush(dashboard([gadget('g2'), gadget('g1', 2), gadget('g3')], 4));
    await new Promise((resolve) => setTimeout(resolve, 50));
    TestBed.tick();
    const second = await next(http, (r) => r.url === '/api/v1/dashboards/d1' && r.method === 'PUT');
    expect(second.request.headers.get('If-Match')).toBe('"4"');
    expect(second.request.body).toEqual({
      name: 'Platform steering',
      gadgets: [
        { id: 'g2', width: 2, height: 2 },
        { id: 'g1', width: 3, height: 2 },
        { id: 'g3', width: 2, height: 2 },
      ],
    });
    second.flush(dashboard([gadget('g2'), gadget('g1', 3), gadget('g3')], 5));
    await new Promise((resolve) => setTimeout(resolve, 50));
    TestBed.tick();
    answerSearches(http);
    expect(texts('.gadget', page()).length).toBe(3);
    expect(page().querySelectorAll<HTMLElement>('.gadget')[1].style.getPropertyValue('--width')).toBe('3');
  });

  it('warns of a dashboard changed elsewhere instead of overwriting it, then reads it again', async () => {
    const { http, page, click, gadgetAction } = await open({ shown: dashboard([gadget('g1'), gadget('g2')]) });
    await gadgetAction(0, '.move-later');
    const save = await next(http, (r) => r.url === '/api/v1/dashboards/d1' && r.method === 'PUT');
    save.flush({ code: 'precondition_failed', status: 412, title: 'Stale' }, { status: 412, statusText: 'Precondition Failed' });
    await new Promise((resolve) => setTimeout(resolve, 50));
    TestBed.tick();
    expect(page().querySelector('.conflict[role="alert"]')?.textContent).toContain('changed elsewhere');
    expect(page().querySelectorAll('.gadget')[0].getAttribute('data-gadget')).toBe('g1');
    expect(page().querySelector('button.add-gadget')).toBeNull();
    expect(page().querySelector('.gadget-menu')).toBeNull();
    await click(page().querySelector('button.reload'));
    const again = await next(http, (r) => r.url === '/api/v1/dashboards/d1' && r.method === 'GET');
    again.flush(dashboard([gadget('g2'), gadget('g1')], 7));
    await new Promise((resolve) => setTimeout(resolve, 50));
    TestBed.tick();
    answerSearches(http);
    expect(page().querySelector('.conflict')).toBeNull();
    expect(page().querySelectorAll('.gadget')[0].getAttribute('data-gadget')).toBe('g2');
  });

  it('adds a gadget from the catalog and removes one once confirmed', async () => {
    const { http, page, texts, click, gadgetAction } = await open({ shown: dashboard([]) });
    expect(page().querySelector('ui-empty-state')?.textContent).toContain('No gadget yet');
    await click(page().querySelector('button.add-gadget'));
    expect(texts('mat-dialog-container .kind [matListItemTitle]', document)).toEqual(['My tickets', 'Filter results', 'Counter', 'Chart', 'Sprint burndown', 'Team workload']);
    await click(document.querySelector('mat-dialog-container .kind'));
    const added = await next(http, (r) => r.url === '/api/v1/dashboards/d1/gadgets');
    expect(added.request.method).toBe('POST');
    expect(added.request.headers.get('If-Match')).toBe('"3"');
    expect(added.request.body).toEqual({ kind: 'my_tickets' });
    added.flush(dashboard([gadget('g1')], 4));
    await new Promise((resolve) => setTimeout(resolve, 300));
    TestBed.tick();
    answerSearches(http);
    await new Promise((resolve) => setTimeout(resolve, 50));
    TestBed.tick();
    expect(texts('.gadget .title')).toEqual(['My tickets']);

    await gadgetAction(0, '.remove');
    expect(document.querySelector('mat-dialog-container')?.textContent).toContain('Remove the gadget “My tickets”');
    await click(Array.from(document.querySelectorAll<HTMLElement>('mat-dialog-container button')).find((b) => b.textContent?.includes('Remove')) ?? null);
    const removed = await next(http, (r) => r.url === '/api/v1/dashboards/d1/gadgets/g1');
    expect([removed.request.method, removed.request.headers.get('If-Match')]).toEqual(['DELETE', '"4"']);
    removed.flush(dashboard([], 5));
    await new Promise((resolve) => setTimeout(resolve, 300));
    TestBed.tick();
    expect(page().querySelector('.gadget')).toBeNull();
  });

  it('adds a counter with its settings, refusing an invalid query, then changes them from its menu', async () => {
    const { http, page, texts, click, gadgetAction } = await open({ shown: dashboard([]) });
    await click(page().querySelector('button.add-gadget'));
    await click(Array.from(document.querySelectorAll('mat-dialog-container .kind')).find((k) => k.textContent?.includes('Counter')) ?? null);
    await new Promise((resolve) => setTimeout(resolve, 300));
    await settle();
    const settings = () => document.querySelector('app-gadget-settings-dialog')!;
    expect(settings().querySelector('h2')?.textContent?.trim()).toBe('Settings: Counter');
    const field = settings().querySelector('textarea') as HTMLTextAreaElement;
    field.value = 'status =';
    field.dispatchEvent(new Event('input'));
    await settle();
    await click(settings().querySelector('button.save'));
    const refused = await next(http, (r) => r.url === '/api/v1/dashboards/d1/gadgets');
    expect(refused.request.body).toEqual({ kind: 'counter', title: null, settings: { query: 'status =' } });
    refused.flush(
      { code: 'query.invalid', status: 400, title: 'The query cannot be run', query: { reason: 'syntax', position: 8, length: 0, expected: ['a value'], found: null } },
      { status: 400, statusText: 'Bad Request' },
    );
    await settle();
    // Shown in the dialog, which stays open; nothing saved, nothing said on the page.
    expect(settings().querySelector('#gadget-query-error .reason')?.textContent).toBe('Character 9: expected a value, found the end of the query.');
    expect(page().querySelector('.notice')).toBeNull();
    expect(page().querySelector('.gadget')).toBeNull();

    field.value = 'status = done';
    field.dispatchEvent(new Event('input'));
    await settle();
    await click(settings().querySelector('button.save'));
    const added = await next(http, (r) => r.url === '/api/v1/dashboards/d1/gadgets');
    expect([added.request.headers.get('If-Match'), added.request.body.settings]).toEqual(['"3"', { query: 'status = done' }]);
    const counter: Gadget = { ...gadget('g1', 1, 1), kind: 'counter', settings: { query: 'status = done' }, query: 'status = done' };
    added.flush(dashboard([counter], 4));
    await new Promise((resolve) => setTimeout(resolve, 300));
    await settle();
    expect(document.querySelector('app-gadget-settings-dialog')).toBeNull();
    (await next(http, (r) => r.url === '/api/v1/search')).flush({ items: [], nextCursor: null, total: 12 });
    await settle();
    expect(texts('.gadget .title')).toEqual(['Counter']);
    expect(texts('app-counter-gadget .value')).toEqual(['12']);

    await gadgetAction(0, '.configure');
    await new Promise((resolve) => setTimeout(resolve, 300));
    await settle();
    expect((settings().querySelector('textarea') as HTMLTextAreaElement).value).toBe('status = done');
    const title = settings().querySelector('input.title') as HTMLInputElement;
    title.value = 'Done';
    title.dispatchEvent(new Event('input'));
    await click(settings().querySelector('button.save'));
    const changed = await next(http, (r) => r.url === '/api/v1/dashboards/d1/gadgets/g1');
    expect([changed.request.method, changed.request.headers.get('If-Match')]).toEqual(['PUT', '"4"']);
    expect(changed.request.body).toEqual({ title: 'Done', settings: { query: 'status = done' }, width: 1, height: 1 });
    changed.flush(dashboard([{ ...counter, title: 'Done' }], 5));
    await new Promise((resolve) => setTimeout(resolve, 300));
    await settle();
    expect(texts('.gadget .title')).toEqual(['Done']);
    expect(await axeViolations(page())).toEqual([]);
  });

  it('reads the gadgets again once a burst of ticket events has ended, without reloading the page', async () => {
    const source = new FakeSource();
    const { http, page } = await open({ shown: dashboard([gadget('g1'), gadget('g2')]), source });
    const searches = () => http.match((r) => r.url === '/api/v1/search');
    expect(searches()).toEqual([]);
    // The dashboard read and recorded as viewed on opening.
    const dashboards = () => http.match((r) => r.url.startsWith('/api/v1/dashboards'));
    dashboards();
    const signal = { topic: 'issue', kind: 'issue.updated', issueId: 'i1', issueKey: 'PLAT-1', actorId: 'a2', projectId: 'p1' };
    source.emit('issue', signal);
    await new Promise((resolve) => setTimeout(resolve, 200));
    source.emit('issue', { ...signal, issueId: 'i2', issueKey: 'PLAT-2' });
    source.emit('notifications');
    await new Promise((resolve) => setTimeout(resolve, REFRESH_DELAY_MS / 2));
    await settle();
    // Still within the burst: nothing read yet.
    expect(searches()).toEqual([]);
    await new Promise((resolve) => setTimeout(resolve, REFRESH_DELAY_MS));
    await settle();
    // Once per gadget, for the whole burst; the dashboard itself is not read again.
    const again = searches();
    expect(again.length).toBe(2);
    expect(dashboards()).toEqual([]);
    for (const search of again) search.flush({ items: [], nextCursor: null, total: 0 });
    await settle();
    expect(page().querySelectorAll('.gadget').length).toBe(2);

    // Notifications alone are not ticket changes.
    source.emit('notifications');
    await new Promise((resolve) => setTimeout(resolve, REFRESH_DELAY_MS + 200));
    await settle();
    expect(searches()).toEqual([]);
  }, 15_000);

  it('makes the dashboard shown the home page from its menu, then no longer (L18-US03)', async () => {
    const { http, page, click, settle } = await open({ shown: dashboard([]) });
    const home = async () => {
      await click(page().querySelector('button.dashboard-menu'));
      const item = document.querySelector('.mat-mdc-menu-panel .home');
      const label = item?.querySelector('.mat-mdc-menu-item-text')?.lastChild?.textContent?.trim();
      await click(item);
      return label;
    };
    const chosen = () => next(http, (r) => r.url === '/api/v1/dashboards/home');
    const listed = async (homeId: string | null) => {
      await settle();
      (await next(http, (r) => r.url === '/api/v1/dashboards' && r.method === 'GET')).flush({ ...LIST, homeId });
      await settle();
    };
    expect(await home()).toBe('Use as my home page');
    let request = await chosen();
    expect([request.request.method, request.request.body]).toEqual(['PUT', { dashboardId: 'd1' }]);
    request.flush(null, { status: 204, statusText: 'No Content' });
    await listed('d1');
    expect(document.querySelector('.mat-mdc-snack-bar-label')?.textContent?.trim()).toBe('“Platform steering” is now your home page.');

    await new Promise((resolve) => setTimeout(resolve, 300));
    expect(await home()).toBe('No longer use as my home page');
    request = await chosen();
    expect(request.request.body).toEqual({ dashboardId: null });
    request.flush({ code: 'forbidden', status: 403, title: 'No' }, { status: 403, statusText: 'Forbidden' });
    await listed('d1');
    expect(page().querySelector('.notice')?.textContent).toBe('You are not allowed to do this.');
  });

  it('opens the dashboard chosen in the selector', async () => {
    const { page, click, navigate } = await open({ shown: dashboard([]) });
    await click(page().querySelector('mat-select .mat-mdc-select-trigger'));
    const options = Array.from(document.querySelectorAll<HTMLElement>('mat-option'));
    expect(options.map((o) => o.textContent?.trim())).toEqual(['Alpha', 'Platform steering']);
    await click(options[0]);
    expect(navigate).toHaveBeenCalledWith(['/dashboards', 'd2']);
  });

  // An arrow key on the closed selector left for another dashboard (RGAA 7.4, L17-US04).
  it('opens the selector on an arrow key instead of leaving for another dashboard', async () => {
    const { page, navigate, settle } = await open({ shown: dashboard([]) });
    // The dashboard shown is the last one: up to the one before.
    arrowUp(page().querySelector('mat-select')!);
    await settle();
    expect(navigate).not.toHaveBeenCalled();
    expect(page().querySelector('mat-select')?.getAttribute('aria-expanded')).toBe('true');
  });

  it('tells when the dashboard of the address is not found, or no longer shared', async () => {
    const missing = await open({ id: 'nope', shown: null });
    expect(missing.page().querySelector('ui-empty-state')?.textContent).toContain('This dashboard is no longer available');
    expect(missing.page().querySelector('button.add-gadget')).toBeNull();
    expect(missing.page().querySelector('button.share')).toBeNull();
    await missing.click(missing.page().querySelector('button.open-first'));
    expect(missing.navigate).toHaveBeenCalledWith(['/dashboards']);
    expect(await axeViolations(missing.page())).toEqual([]);
  });

  const SHARED: DashboardList = {
    items: [
      { id: 'd2', name: 'Alpha', owner: null, mine: true, access: 'owner', shared: false, version: 1 },
      { id: 'd1', name: 'Platform steering', owner: { accountId: 'lb', displayName: 'Lucas Bernard' }, mine: false, access: 'viewer', shared: true, version: 3 },
    ],
    openingId: 'd1',
  homeId: null,
  };
  const SHARES: DashboardShare[] = [
    { id: 's1', target: 'team', targetId: 't1', name: 'Platform', role: 'viewer' },
    { id: 's2', target: 'member', targetId: 'me', name: 'Camille Martin', role: 'viewer' },
  ];

  it('shows a shared dashboard read only, whose it is and whom it is shared with', async () => {
    const viewer = dashboard([gadget('g1')], 3, { mine: false, access: 'viewer', canEdit: false, canShare: false, canDelete: false, shares: SHARES });
    const { page, texts, click } = await open({ list: SHARED, shown: viewer });
    expect(texts('.sharing')).toEqual(['Dashboard of Lucas Bernard · read only · shared with the Platform team and Camille Martin']);
    expect(page().querySelector('button.add-gadget')).toBeNull();
    expect(page().querySelector('button.share')).toBeNull();
    expect(page().querySelector('.gadget-menu')).toBeNull();
    expect(page().querySelectorAll('.gadget.cdk-drag-disabled').length).toBe(1);
    await click(page().querySelector('button.dashboard-menu'));
    expect(document.querySelector('.mat-mdc-menu-panel .rename')).toBeNull();
    expect(document.querySelector('.mat-mdc-menu-panel .delete')).toBeNull();
    expect(document.querySelector('.mat-mdc-menu-panel .new-dashboard')).not.toBeNull();
    (document.querySelector('.mat-mdc-menu-panel .new-dashboard') as HTMLElement).dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    await click(page().querySelector('mat-select .mat-mdc-select-trigger'));
    expect(texts('mat-optgroup .mat-mdc-optgroup-label', document)).toEqual(['My dashboards', 'Shared with me']);
    expect(texts('mat-option', document)).toEqual(['Alpha', 'Platform steering']);
    expect(await axeViolations(page())).toEqual([]);
  });

  it('lets an editor change the dashboard and share it, the dialog writing through the page', async () => {
    const editor = dashboard([gadget('g1')], 3, { mine: false, access: 'editor', canEdit: true, canShare: true, canDelete: false, shares: SHARES });
    const { http, page, click } = await open({ list: SHARED, shown: editor });
    expect(page().querySelector('button.add-gadget')).not.toBeNull();
    expect(page().querySelector('.gadget-menu')).not.toBeNull();
    await click(page().querySelector('button.share'));
    expect(document.querySelector('mat-dialog-container h2')?.textContent).toContain('Share “Platform steering”');
    await click(document.querySelector('mat-dialog-container .share .revoke'));
    const revoke = await next(http, (r) => r.url === '/api/v1/dashboards/d1/shares/s1' && r.method === 'DELETE');
    expect(revoke.request.headers.get('If-Match')).toBe('"3"');
    revoke.flush(dashboard([gadget('g1')], 4, { ...editor, version: 4, shares: [SHARES[1]] }));
    await settle();
    expect(page().querySelector('.sharing')?.textContent).toContain('shared with Camille Martin');
    (await next(http, (r) => r.url === '/api/v1/dashboards' && r.method === 'GET')).flush(SHARED);
    // The member revokes their own access: the page opens another dashboard.
    await click(document.querySelector('mat-dialog-container .share .revoke'));
    const own = await next(http, (r) => r.url === '/api/v1/dashboards/d1/shares/s2' && r.method === 'DELETE');
    expect(own.request.headers.get('If-Match')).toBe('"4"');
    own.flush(null, { status: 204, statusText: 'No Content' });
    await settle();
    expect(document.querySelector('mat-dialog-container')).toBeNull();
  });

  it('reads the dashboard shown again when it changes elsewhere, and the list when its shares change', async () => {
    const source = new FakeSource();
    const { http, page } = await open({ shown: dashboard([gadget('g1')]), source });
    http.match((r) => r.url.startsWith('/api/v1/dashboards'));
    source.emit('dashboard', { topic: 'dashboard', kind: 'dashboard.updated', dashboardId: 'd1' });
    source.emit('dashboard', { topic: 'dashboard', kind: 'dashboard.updated', dashboardId: 'd1' });
    source.emit('dashboard', { topic: 'dashboard', kind: 'dashboard.updated', dashboardId: 'other' });
    await new Promise((resolve) => setTimeout(resolve, RELOAD_DELAY_MS + 100));
    await settle();
    const reads = http.match((r) => r.url === '/api/v1/dashboards/d1' && r.method === 'GET');
    expect(reads.length).toBe(1);
    expect(http.match((r) => r.url === '/api/v1/dashboards')).toEqual([]);
    reads[0].flush(dashboard([gadget('g1'), gadget('g2')], 4));
    await settle();
    answerSearches(http);
    await settle();
    expect(page().querySelectorAll('.gadget').length).toBe(2);
    expect(http.match((r) => r.url === '/api/v1/search')).toEqual([]);

    // No longer shared: the list is read again, and the dashboard is no longer available.
    source.emit('dashboard', { topic: 'dashboard', kind: 'dashboard.shared', dashboardId: 'd1' });
    await new Promise((resolve) => setTimeout(resolve, RELOAD_DELAY_MS + 100));
    await settle();
    (await next(http, (r) => r.url === '/api/v1/dashboards' && r.method === 'GET')).flush(LIST);
    (await next(http, (r) => r.url === '/api/v1/dashboards/d1' && r.method === 'GET')).flush(
      { code: 'not_found', status: 404, title: 'Not found' },
      { status: 404, statusText: 'Not found' },
    );
    await settle();
    expect(page().querySelector('ui-empty-state')?.textContent).toContain('no longer available');
    // A ticket event does not read the dashboard again.
    source.emit('issue', { topic: 'issue', kind: 'issue.updated', issueId: 'i1', issueKey: 'PLAT-1', projectId: 'p1' });
    await new Promise((resolve) => setTimeout(resolve, RELOAD_DELAY_MS + 100));
    await settle();
    expect(http.match((r) => r.url.startsWith('/api/v1/dashboards'))).toEqual([]);
  }, 15_000);
});
