/**
 * Tests of a Scrum board's reports (L09-US04, L09-US05) through the board
 * page, the API mocked at the HTTP level and the real translations: where
 * the last day of the burndown stands, the active sprint's burndown by
 * default, the same values as a table, a closed sprint picked, no sprint
 * started yet; the velocity of the last six sprints then of the last three,
 * as a table, sprints estimated in another unit, no sprint closed yet;
 * failures and accessibility.
 */
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { provideRouter, withComponentInputBinding } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';
import { Board, Burndown, EVENT_SOURCE, EventSourceLike, Realtime, Sprint, Velocity, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { BoardPage } from './board-page';
import { burndownSummary, defaultSprint } from './burndown-summary';
import { velocityBars } from './velocity-card';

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

const NO_VELOCITY: Velocity = { estimation: 'points', last: 6, sprints: [], average: null };

/** The velocity of the closed sprints `n` of `numbers`: n + 2 committed, n completed. */
function velocity(numbers: number[], last = 6): Velocity {
  return {
    estimation: 'points',
    last,
    sprints: numbers.map((n) => ({
      sprint: { ...sprint(`c${n}`, `PLAT Sprint ${n}`, 'closed'), committedEstimate: n + 2, completedEstimate: n },
      estimation: 'points',
      committed: n + 2,
      completed: n,
      committedCount: 2,
      completedCount: 1,
    })),
    average: numbers.length ? numbers.reduce((a, b) => a + b, 0) / numbers.length : null,
  };
}

describe('the velocity bars', () => {
  it('keep the estimates of comparable sprints and note the others with their unit', () => {
    const v = velocity([1, 2]);
    const other = { ...v.sprints[1], committed: null, completed: null, estimation: 'hours' as const };
    const unknown = { ...v.sprints[1], committed: undefined, completed: undefined, estimation: null };
    expect(velocityBars({ ...v, sprints: [v.sprints[0], other, unknown] }, (unit) => `in ${unit}`)).toEqual([
      { id: 'c1', label: 'PLAT Sprint 1', committed: 3, completed: 1, note: null },
      { id: 'c2', label: 'PLAT Sprint 2', committed: null, completed: null, note: 'in hours' },
      { id: 'c2', label: 'PLAT Sprint 2', committed: null, completed: null, note: null },
    ]);
  });
});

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
  /** The reports, reached from the board's views; `direct`: opened by their address (`?view=reports`). */
  async function open(sprints: Sprint[] | null, velocityOf: Velocity | null = NO_VELOCITY, direct = false) {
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
    await harness.navigateByUrl(direct ? '/boards/b1?view=reports' : '/boards/b1');
    await reply((url) => url === '/api/v1/boards/b1', BOARD);
    const page = () => harness.routeNativeElement as HTMLElement;
    const text = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, ' ').trim();
    const click = async (element: Element | null | undefined) => {
      if (!element) throw new Error('nothing to click');
      (element as HTMLElement).click();
      await settle();
    };
    /** The cards, then the backlog, then the "Reports" view. */
    async function openFromViews() {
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
        epics: [],
        sprints: [],
        backlog: { items: [], totals: { count: 0, estimate: 0, done: 0, unestimated: 0 } },
      });
      await click(page().querySelectorAll('.views button')[2]);
    }
    if (!direct) await openFromViews();
    if (sprints) await reply((url) => url === '/api/v1/boards/b1/sprints', { items: sprints });
    else await reply((url) => url === '/api/v1/boards/b1/sprints', { code: 'internal', status: 500, title: 'Internal' }, 500);
    if (velocityOf) await reply((url) => url === '/api/v1/boards/b1/velocity?last=6', velocityOf);
    else await reply((url) => url === '/api/v1/boards/b1/velocity?last=6', { code: 'internal', status: 500, title: 'Internal' }, 500);
    // The project's versions (L09-US06).
    await reply((url) => url === '/api/v1/nodes/p1/versions?archived=false', { items: [], canManage: false });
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

  it('opens on the reports when the address asks, as the burndown gadget links (L14-US03)', async () => {
    const { page, reply, text } = await open([ACTIVE], NO_VELOCITY, true);
    await reply((url) => url === '/api/v1/sprints/sp2/burndown', burndown(ACTIVE, [12, 8, null, null]));
    expect(text(page().querySelector('.card-title'))).toBe('Burndown · PLAT Sprint 2');
    expect(page().querySelector('.views [aria-pressed="true"], .views .mat-button-toggle-checked')?.textContent?.trim()).toBe('Reports');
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
  it('draws the velocity of the last six sprints, then of the last three, then as a table', async () => {
    const { page, reply, text, click } = await open([CLOSED], velocity([1, 2, 3, 4, 5, 6]));
    await reply((url) => url === '/api/v1/sprints/sp1/burndown', burndown(CLOSED, [9, 6, 6, 0]));
    const card = () => page().querySelector('app-velocity')!;
    expect(text(card().querySelector('.card-title'))).toBe('Velocity');
    expect(text(card().querySelector('.sentence'))).toBe('Average: 3.5 pts completed per sprint.');
    const svg = card().querySelector('ui-velocity-chart svg')!;
    expect(svg.getAttribute('aria-label')).toBe('Average: 3.5 pts completed per sprint.');
    expect(svg.querySelectorAll('.committed').length).toBe(6);
    expect(svg.querySelectorAll('.completed').length).toBe(6);
    expect(await axeViolations(page())).toEqual([]);

    await click(card().querySelector('mat-select'));
    expect(Array.from(document.querySelectorAll('mat-option')).map((o) => text(o))).toEqual([
      'Last 3 sprints',
      'Last 6 sprints',
      'Last 9 sprints',
      'Last 12 sprints',
    ]);
    await click(document.querySelectorAll('mat-option')[0]);
    await reply((url) => url === '/api/v1/boards/b1/velocity?last=3', velocity([4, 5, 6], 3));
    expect(text(card().querySelector('.sentence'))).toBe('Average: 5 pts completed per sprint.');
    expect(card().querySelectorAll('ui-velocity-chart svg .completed').length).toBe(3);

    await click(card().querySelectorAll('.view-toggle button')[1]);
    expect(card().querySelector('ui-velocity-chart svg')).toBeNull();
    expect(text(card().querySelector('caption'))).toBe('Velocity of the last 3 closed sprints');
    const rows = Array.from(card().querySelectorAll('ui-velocity-chart tbody tr, ui-velocity-chart tfoot tr')).map((r) =>
      Array.from(r.querySelectorAll('th, td')).map((c) => text(c)),
    );
    expect(rows).toEqual([
      ['PLAT Sprint 4', '6 pts', '4 pts'],
      ['PLAT Sprint 5', '7 pts', '5 pts'],
      ['PLAT Sprint 6', '8 pts', '6 pts'],
      ['Average', '', '5 pts'],
    ]);
    expect(await axeViolations(page())).toEqual([]);
  });

  it('notes the sprints estimated in another unit, out of the average', async () => {
    const mixed = velocity([1, 2]);
    const changed: Velocity = {
      ...mixed,
      estimation: 'hours',
      average: null,
      sprints: mixed.sprints.map((s) => ({ ...s, committed: null, completed: null })),
    };
    const { page, reply, text, click } = await open([CLOSED], changed);
    await reply((url) => url === '/api/v1/sprints/sp1/burndown', burndown(CLOSED, [9, 6, 6, 0]));
    const card = () => page().querySelector('app-velocity')!;
    expect(text(card().querySelector('.sentence'))).toBe('None of these sprints was estimated in hours: no average yet.');
    expect(card().querySelectorAll('ui-velocity-chart svg rect').length).toBe(0);
    await click(card().querySelectorAll('.view-toggle button')[1]);
    const rows = Array.from(card().querySelectorAll('tbody tr')).map((r) => Array.from(r.querySelectorAll('th, td')).map((c) => text(c)));
    expect(rows).toEqual([
      ['PLAT Sprint 1', 'Estimated in story points'],
      ['PLAT Sprint 2', 'Estimated in story points'],
    ]);
    expect(card().querySelector('tfoot')).toBeNull();
  });

  it('waits for a first sprint to close', async () => {
    const { page, reply, text } = await open([ACTIVE]);
    await reply((url) => url === '/api/v1/sprints/sp2/burndown', burndown(ACTIVE, [12, null, null, null]));
    expect(text(page().querySelector('app-velocity .empty'))).toBe('No sprint closed yet: the velocity shows once one closes.');
    expect(page().querySelector('ui-velocity-chart')).toBeNull();
  });

  it('tells when the velocity cannot be read', async () => {
    const { page } = await open([], null);
    expect(page().querySelector('app-velocity ui-error-state')).not.toBeNull();
  });
});
