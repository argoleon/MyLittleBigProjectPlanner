/**
 * Tests of a Scrum board's reports (L09-US04) through the board page, the
 * API mocked at the HTTP level and the real translations: where the last
 * day of the burndown stands, the active sprint's burndown by default, the
 * same values as a table, a closed sprint picked, no sprint started yet,
 * failures and accessibility.
 */
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { provideRouter, withComponentInputBinding } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';
import { Board, Burndown, EVENT_SOURCE, EventSourceLike, Realtime, Sprint, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { BoardPage } from './board-page';
import { burndownSummary, defaultSprint } from './burndown-summary';

const BOARD: Board = {
  id: 'b1',
  node: { id: 'p1', key: 'PLAT', name: 'Identity platform', nodeType: 'project', archived: false },
  name: 'Platform Scrum',
  kind: 'scrum',
  filter: 'project = PLAT',
  estimation: 'points',
  swimlanes: 'none',
  quickFilters: [],
  columns: [],
  canManage: true,
  canPlan: true,
  version: 1,
};

function sprint(id: string, name: string, state: Sprint['state']): Sprint {
  return { id, boardId: 'b1', boardName: 'Platform Scrum', name, state, startDate: '2026-11-09', endDate: '2026-11-12', version: 2 };
}

const ACTIVE = sprint('sp2', 'PLAT Sprint 2', 'active');
const CLOSED = sprint('sp1', 'PLAT Sprint 1', 'closed');

function burndown(of: Sprint, remaining: (number | null)[]): Burndown {
  const ideal = [9, 6, 6, 0];
  return {
    sprint: of,
    estimation: 'points',
    start: 12,
    days: ['2026-11-09', '2026-11-10', '2026-11-11', '2026-11-12'].map((date, i) => ({
      date,
      working: i !== 2,
      ideal: ideal[i],
      remaining: remaining[i],
      added: 0,
      removed: 0,
      completed: 0,
    })),
  };
}

describe('the burndown summary', () => {
  it('tells where the last known day stands against the ideal line', () => {
    expect(burndownSummary(burndown(ACTIVE, [12, 8, null, null]))).toEqual({ date: '2026-11-10', remaining: 8, position: 'above', gap: 2 });
    expect(burndownSummary(burndown(ACTIVE, [9, 5, 6, 0]))).toEqual({ date: '2026-11-12', remaining: 0, position: 'on', gap: 0 });
    expect(burndownSummary(burndown(ACTIVE, [7.5, null, null, null]))).toEqual({ date: '2026-11-09', remaining: 7.5, position: 'below', gap: 1.5 });
    expect(burndownSummary(burndown(ACTIVE, [null, null, null, null]))).toEqual({ date: null, remaining: 12, position: 'on', gap: 0 });
  });

  it('opens on the active sprint, else the last closed one', () => {
    expect(defaultSprint([CLOSED, ACTIVE])).toBe(ACTIVE);
    expect(defaultSprint([CLOSED])).toBe(CLOSED);
    expect(defaultSprint([])).toBeNull();
  });
});

class FakeSource implements EventSourceLike {
  readyState = 1;
  onerror: ((event: Event) => unknown) | null = null;
  onopen: ((event: Event) => unknown) | null = null;
  addEventListener(): void {
    // The reports follow no signal.
  }
  close(): void {
    this.readyState = 2;
  }
}

describe('the reports of a Scrum board', () => {
  async function open(sprints: Sprint[] | null) {
    TestBed.configureTestingModule({
      providers: [
        provideRouter([{ path: 'boards/:id', component: BoardPage }], withComponentInputBinding()),
        provideApi(),
        provideHttpClientTesting(),
        provideI18nTesting(),
        provideMaterialDefaults(),
        { provide: EVENT_SOURCE, useValue: () => new FakeSource() },
      ],
    });
    const http = TestBed.inject(HttpTestingController);
    const settle = async () => {
      for (let i = 0; i < 3; i++) {
        await new Promise((resolve) => setTimeout(resolve, 20));
        TestBed.tick();
      }
    };
    const reply = async (match: (url: string) => boolean, body: object | null, status = 200): Promise<TestRequest> => {
      let request: TestRequest | undefined;
      for (let i = 0; i < 50 && !request; i++) {
        [request] = http.match((r) => match(r.urlWithParams));
        if (!request) await new Promise((resolve) => setTimeout(resolve, 20));
      }
      if (!request) throw new Error('no matching request');
      request.flush(body, { status, statusText: status < 400 ? 'OK' : 'Error', headers: status >= 400 ? { 'content-type': 'application/problem+json' } : {} });
      await settle();
      return request;
    };
    TestBed.inject(Realtime).start();
    const harness = await RouterTestingHarness.create();
    await harness.navigateByUrl('/boards/b1');
    await reply((url) => url === '/api/v1/boards/b1', BOARD);
    await reply((url) => url === '/api/v1/boards/b1/cards?swimlanes=none', {
      columns: [],
      swimlanes: 'none',
      lanes: [],
      total: 0,
      unmapped: 0,
      truncated: false,
      sprint: null,
    });
    await reply((url) => url === '/api/v1/boards/b1/backlog', {
      estimation: 'points',
      canPlan: true,
      truncated: false,
      sprints: [],
      backlog: { items: [], totals: { count: 0, estimate: 0, done: 0, unestimated: 0 } },
    });
    const page = () => harness.routeNativeElement as HTMLElement;
    const text = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, ' ').trim();
    const click = async (element: Element | null | undefined) => {
      if (!element) throw new Error('nothing to click');
      (element as HTMLElement).click();
      await settle();
    };
    await click(page().querySelectorAll('.views button')[2]);
    if (sprints) await reply((url) => url === '/api/v1/boards/b1/sprints', { items: sprints });
    else await reply((url) => url === '/api/v1/boards/b1/sprints', { code: 'internal', status: 500, title: 'Internal' }, 500);
    return { http, page, reply, settle, text, click };
  }

  afterEach(async () => {
    await new Promise((resolve) => setTimeout(resolve, 100));
    TestBed.inject(HttpTestingController).verify({ ignoreCancelled: true });
  });

  it('draws the active sprint’s burndown, then the same values as a table', async () => {
    const { page, reply, text, click } = await open([ACTIVE, CLOSED, sprint('sp3', 'PLAT Sprint 3', 'future')]);
    await reply((url) => url === '/api/v1/sprints/sp2/burndown', burndown(ACTIVE, [12, 8, null, null]));
    expect(page().querySelector('app-backlog')).toBeNull();
    expect(text(page().querySelector('.card-title'))).toBe('Burndown · PLAT Sprint 2');
    expect(text(page().querySelector('.unit'))).toBe('Story points');
    expect(text(page().querySelector('.sentence'))).toBe('8 pts left on Nov 10, 2 pts more than the ideal line.');
    const svg = page().querySelector('ui-burndown-chart svg')!;
    expect(svg.getAttribute('aria-label')).toBe('8 pts left on Nov 10, 2 pts more than the ideal line.');
    expect(svg.querySelector('.remaining')).not.toBeNull();
    // The started sprints only.
    await click(page().querySelector('mat-select'));
    expect(Array.from(document.querySelectorAll('mat-option')).map((o) => text(o))).toEqual(['PLAT Sprint 2', 'PLAT Sprint 1']);
    await click(document.querySelectorAll('mat-option')[0]);

    await click(page().querySelectorAll('.view-toggle button')[1]);
    expect(page().querySelector('ui-burndown-chart svg')).toBeNull();
    const rows = Array.from(page().querySelectorAll('ui-burndown-chart tbody tr')).map((r) =>
      Array.from(r.querySelectorAll('th, td')).map((c) => text(c)),
    );
    expect(rows).toEqual([
      ['Nov 9', '12 pts', '9 pts'],
      ['Nov 10', '8 pts', '6 pts'],
      ['Nov 11', '–', '6 pts'],
      ['Nov 12', '–', '0 pts'],
    ]);
    expect(await axeViolations(page())).toEqual([]);
  });

  it('shows a closed sprint picked', async () => {
    const { page, reply, text, click } = await open([ACTIVE, CLOSED]);
    await reply((url) => url === '/api/v1/sprints/sp2/burndown', burndown(ACTIVE, [12, null, null, null]));
    await click(page().querySelector('mat-select'));
    await click(document.querySelectorAll('mat-option')[1]);
    await reply((url) => url === '/api/v1/sprints/sp1/burndown', burndown(CLOSED, [9, 6, 6, 0]));
    expect(text(page().querySelector('.card-title'))).toBe('Burndown · PLAT Sprint 1');
    expect(text(page().querySelector('.sentence'))).toBe('0 pts left on Nov 12, on the ideal line.');
    expect(await axeViolations(page())).toEqual([]);
  });

  it('waits for a first sprint to start', async () => {
    const { page, text } = await open([sprint('sp3', 'PLAT Sprint 3', 'future')]);
    expect(text(page().querySelector('.empty'))).toBe('No sprint started yet: the burndown shows once one starts.');
    expect(page().querySelector('ui-burndown-chart')).toBeNull();
  });

  it('tells when the sprints cannot be read', async () => {
    const { page } = await open(null);
    expect(page().querySelector('app-reports ui-error-state')).not.toBeNull();
  });
});
