/**
 * Tests of the dashboards page (L14-US01), the API mocked at the HTTP level
 * and the real translations: none yet and the first one created; the one
 * to open first, recorded as viewed; gadgets moved and resized from the
 * keyboard, saved one write after another with the version each returns;
 * a stale write warned of instead of overwriting; gadgets added from the
 * catalog and removed; a dashboard not found; accessibility.
 */
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { MatDialog } from '@angular/material/dialog';
import { Router, provideRouter } from '@angular/router';
import { Dashboard, DashboardList, Gadget, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { DashboardsPage } from './dashboards-page';

const QUERY = 'assignee = currentUser() AND statusCategory != done ORDER BY priority DESC, updated DESC';

function gadget(id: string, width = 2, height = 2, title: string | null = null): Gadget {
  return { id, kind: 'my_tickets', title, width, height, settings: {}, query: QUERY };
}

function dashboard(gadgets: Gadget[], version = 3, overrides: Partial<Dashboard> = {}): Dashboard {
  return {
    id: 'd1',
    name: 'Platform steering',
    owner: { accountId: 'me', displayName: 'Lucas Bernard' },
    mine: true,
    canEdit: true,
    canDelete: true,
    gadgets,
    version,
    ...overrides,
  };
}

const LIST: DashboardList = {
  items: [
    { id: 'd2', name: 'Alpha', owner: null, mine: true, version: 1 },
    { id: 'd1', name: 'Platform steering', owner: null, mine: true, version: 3 },
  ],
  openingId: 'd1',
};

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

  async function open(options: { list?: DashboardList; shown?: Dashboard | null; id?: string } = {}) {
    TestBed.configureTestingModule({
      providers: [provideRouter([]), provideApi(), provideHttpClientTesting(), provideI18nTesting(), provideMaterialDefaults()],
    });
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
    const { http, page, click, navigate } = await open({ list: { items: [], openingId: null } });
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
    expect(texts('mat-dialog-container .kind [matListItemTitle]', document)).toEqual(['My tickets']);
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

  it('opens the dashboard chosen in the selector', async () => {
    const { page, click, navigate } = await open({ shown: dashboard([]) });
    await click(page().querySelector('mat-select .mat-mdc-select-trigger'));
    const options = Array.from(document.querySelectorAll<HTMLElement>('mat-option'));
    expect(options.map((o) => o.textContent?.trim())).toEqual(['Alpha', 'Platform steering']);
    await click(options[0]);
    expect(navigate).toHaveBeenCalledWith(['/dashboards', 'd2']);
  });

  it('tells when the dashboard of the address is not found', async () => {
    const missing = await open({ id: 'nope', shown: null });
    expect(missing.page().querySelector('ui-error-state')).not.toBeNull();
    expect(missing.page().querySelector('button.add-gadget')).toBeNull();
  });
});
