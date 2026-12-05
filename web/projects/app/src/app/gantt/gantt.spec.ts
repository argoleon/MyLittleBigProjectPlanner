/**
 * Tests of the multi-project Gantt (L12-US02): its rows and dependencies
 * from the API's answer, the query of a node's Gantt, the scale of the
 * address; then the screen, the API mocked at the HTTP level and the real
 * translations: the query of the address run, projects and tickets in the
 * table beside the timeline, milestones, the scale in the address, the last
 * query remembered, a refused query, an empty, a failed and a truncated
 * Gantt, and accessibility. Rescheduling (L12-US03): the dates a drag
 * gives, the chart patched after a save, a bar dropped saved with the
 * version read, the dialog of a ticket with assignments (calendar or
 * working days, the overload by resource, forcing it, cancelling), and a
 * refusal putting the bar back. Dependencies (L12-US04): those not met
 * listed, one drawn saved with its lag and the chart read again in place,
 * a cycle refused. Keyboard and table view (L12-US05): rows read and moved
 * between with the keys, a move previewed then saved or put back, the
 * dependencies listed, added and removed in their dialog, the shortcuts,
 * and the table view in the address with its dates changed.
 */
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { By } from '@angular/platform-browser';
import { Router, provideRouter, withComponentInputBinding } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';
import {
  AuthService,
  EVENT_SOURCE,
  EventSourceLike,
  Gantt,
  GanttDrag,
  GanttTicket,
  GanttTimeline,
  Realtime,
  dayOf,
  provideApi,
  provideMaterialDefaults,
} from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { LAST_QUERY_KEY, concernsGantt, datesOf, dependenciesOf, ganttChart, ganttQueryOf, openingDay, scaleOf, withTicket } from './gantt-lines';
import { GanttPage, LIVE_DELAY_MS } from './gantt-page';
import { ganttTableRows, shortLag } from './gantt-table';

const TASK_TYPE = {
  id: 't-task',
  key: 'task',
  label: 'Task',
  labelTranslations: { en: 'Task' },
  icon: 'task_alt',
  color: 'task',
  isSubtask: false,
  isMilestone: false,
  parentIds: [],
};
const STATUS = { id: 's-todo', key: 'todo', label: 'To do', category: 'todo' as const };

function ticket(id: string, key: string, projectId: string, dates: [string | null, string | null], more: Partial<GanttTicket> = {}): GanttTicket {
  return {
    id,
    key,
    summary: `Ticket ${key}`,
    projectId,
    type: TASK_TYPE,
    status: STATUS,
    assignee: { id: 'a1', name: 'Lucas Bernard' },
    startDate: dates[0],
    dueDate: dates[1],
    progress: 0,
    milestone: false,
    version: 1,
    assignmentCount: 0,
    ...more,
  };
}

/** Two projects, PLAT (a task, a milestone, an undated task) and CRM (a task), PLAT-142 before CRM-224. */
const GANTT: Gantt = {
  projects: [
    { id: 'p-plat', key: 'PLAT', name: 'Identity platform', start: '2026-11-02', end: '2026-12-18', progress: 33, canEdit: true },
    { id: 'p-crm', key: 'CRM', name: 'Customer portal', start: '2026-11-16', end: '2027-01-22', progress: 0, canEdit: false },
  ],
  rows: [
    ticket('i1', 'PLAT-142', 'p-plat', ['2026-11-09', '2026-12-04'], { progress: 50, summary: 'Migrate the authentication' }),
    ticket('i2', 'PLAT-150', 'p-plat', [null, '2026-12-09'], { milestone: true, summary: 'OIDC in acceptance', assignee: null }),
    ticket('i3', 'PLAT-160', 'p-plat', [null, null]),
    ticket('i4', 'CRM-224', 'p-crm', ['2026-12-14', '2027-01-22']),
  ],
  dependencies: [
    { id: 'l1', predecessorId: 'i1', successorId: 'i2', lagDays: 0, earliestStart: '2026-12-07', violated: false },
    // CRM-224 starts on 14 December, five working days after PLAT-150 are needed.
    { id: 'l2', predecessorId: 'i2', successorId: 'i4', lagDays: 5, earliestStart: '2026-12-17', violated: true },
  ],
  truncated: false,
  maxRows: 5000,
};

describe('the Gantt rules', () => {
  it('puts each project’s summary before its tickets, a milestone on its one day', () => {
    const chart = ganttChart(GANTT);
    expect(chart.lines.map((line) => [line.kind, line.key])).toEqual([
      ['group', 'PLAT'],
      ['task', 'PLAT-142'],
      ['milestone', 'PLAT-150'],
      ['task', 'PLAT-160'],
      ['group', 'CRM'],
      ['task', 'CRM-224'],
    ]);
    // Tickets of a project the reader may edit move; summaries never.
    expect(chart.rows).toEqual([
      { kind: 'group', start: dayOf('2026-11-02'), end: dayOf('2026-12-18'), progress: 0.33 },
      { kind: 'task', start: dayOf('2026-11-09'), end: dayOf('2026-12-04'), progress: 0.5, editable: true },
      { kind: 'milestone', start: dayOf('2026-12-09'), end: dayOf('2026-12-09'), editable: true },
      { kind: 'task', start: null, end: null, progress: 0, editable: true },
      { kind: 'group', start: dayOf('2026-11-16'), end: dayOf('2027-01-22'), progress: 0 },
      { kind: 'task', start: dayOf('2026-12-14'), end: dayOf('2027-01-22'), progress: 0, editable: false },
    ]);
    // By row: PLAT-142 (1) → PLAT-150 (2) → CRM-224 (5), the second not met.
    expect(chart.links).toEqual([
      { from: 1, to: 2, violated: false },
      { from: 2, to: 5, violated: true },
    ]);
    expect(
      chart.violations.map((v) => [v.id, v.predecessor.key, v.successor.key, v.lag, v.start, v.earliest]),
    ).toEqual([['l2', 'PLAT-150', 'CRM-224', 5, '2026-12-14', '2026-12-17']]);
  });

  it('leaves out a dependency on a ticket it does not show', () => {
    const chart = ganttChart({
      ...GANTT,
      dependencies: [{ id: 'l3', predecessorId: 'elsewhere', successorId: 'i1', lagDays: 0, earliestStart: null, violated: true }],
    });
    expect(chart.links).toEqual([]);
    expect(chart.violations).toEqual([]);
  });

  it('plans a project’s tickets, or those of the projects under a program or a portfolio', () => {
    expect(ganttQueryOf({ type: 'project', key: 'PLAT' })).toBe('project = "PLAT" ORDER BY start');
    expect(ganttQueryOf({ type: 'program', key: 'PROG-MODSI' })).toBe('project IN descendantsOf("PROG-MODSI") ORDER BY start');
    expect(ganttQueryOf({ type: 'portfolio', key: 'PORTF-IT' })).toBe('project IN descendantsOf("PORTF-IT") ORDER BY start');
  });

  it('opens on today within the tickets’ dates, else on their first day', () => {
    const rows = ganttChart(GANTT).rows;
    expect(openingDay(rows, dayOf('2026-12-01'))).toBe(dayOf('2026-12-01'));
    expect(openingDay(rows, dayOf('2026-10-15'))).toBe(dayOf('2026-11-02'));
    expect(openingDay(rows, dayOf('2027-06-01'))).toBe(dayOf('2026-11-02'));
    expect(openingDay([{ kind: 'task', start: null, end: null }], dayOf('2026-12-01'))).toBeNull();
  });

  it('gives a drag’s dates: a ticket’s it had, a milestone’s one day', () => {
    const [, task, milestone] = ganttChart(GANTT).lines;
    const drag = (start: string | null, end: string | null): GanttDrag => ({
      row: 1,
      mode: 'move',
      from: { start: null, end: null },
      to: { start: start === null ? null : dayOf(start), end: end === null ? null : dayOf(end) },
      days: 7,
    });
    expect(datesOf(task, drag('2026-11-16', '2026-12-11'))).toEqual({ startDate: '2026-11-16', dueDate: '2026-12-11' });
    // PLAT-150 has a due date only: it keeps having one.
    expect(datesOf(milestone, drag('2026-12-16', '2026-12-16'))).toEqual({ startDate: null, dueDate: '2026-12-16' });
  });

  it('patches a ticket saved and its project’s span, without loading again', () => {
    const patched = withTicket(GANTT, 'i1', { startDate: '2026-10-26', dueDate: '2026-12-25' }, 4);
    expect(patched.rows[0]).toMatchObject({ startDate: '2026-10-26', dueDate: '2026-12-25', version: 4 });
    expect(patched.projects[0]).toMatchObject({ start: '2026-10-26', end: '2026-12-25' });
    expect(patched.projects[1]).toBe(GANTT.projects[1]);
    expect(withTicket(GANTT, 'nowhere', { startDate: null, dueDate: null }, 1)).toBe(GANTT);
  });

  it('reads the scale of the address, the week otherwise', () => {
    expect(scaleOf('quarter')).toBe('quarter');
    expect(scaleOf('day')).toBe('day');
    expect(scaleOf(undefined)).toBe('week');
    expect(scaleOf('year')).toBe('week');
  });

  it('gives each line its dependencies, by index, and the table its predecessors and first day allowed', () => {
    const chart = ganttChart(GANTT);
    expect(chart.dependencies).toEqual([
      { id: 'l1', from: 1, to: 2, lag: 0, earliest: '2026-12-07', violated: false },
      { id: 'l2', from: 2, to: 5, lag: 5, earliest: '2026-12-17', violated: true },
    ]);
    const milestone = dependenciesOf(chart, 2);
    expect(milestone.predecessors.map((d) => d.id)).toEqual(['l1']);
    expect(milestone.successors.map((d) => d.id)).toEqual(['l2']);
    expect(dependenciesOf(chart, 3)).toEqual({ predecessors: [], successors: [] });

    const rows = ganttTableRows(chart);
    expect(rows.map((row) => [row.index, row.line.key])).toEqual(chart.lines.map((line, index) => [index, line.key]));
    expect(rows[2].predecessors).toEqual([{ key: 'PLAT-142', lag: 0, violated: false }]);
    expect(rows[2].earliest).toBeNull();
    expect(rows[5].predecessors).toEqual([{ key: 'PLAT-150', lag: 5, violated: true }]);
    // Several not met: the latest first day allowed.
    const twice = ganttTableRows(
      ganttChart({
        ...GANTT,
        dependencies: [
          ...GANTT.dependencies,
          { id: 'l3', predecessorId: 'i1', successorId: 'i4', lagDays: 0, earliestStart: '2026-12-21', violated: true },
        ],
      }),
    );
    expect(twice[5].earliest).toBe('2026-12-21');
    expect([shortLag(0), shortLag(3), shortLag(-2)]).toEqual(['', '+3', '−2']);
  });

  it('hears of its tickets and of its projects’ tickets only (L12-US06)', () => {
    expect(concernsGantt(GANTT, { issueId: 'i4', projectId: 'p-other' })).toBe(true);
    // A ticket created in a project shown.
    expect(concernsGantt(GANTT, { issueId: 'new', projectId: 'p-crm' })).toBe(true);
    expect(concernsGantt(GANTT, { issueId: 'elsewhere', projectId: 'p-ops' })).toBe(false);
    expect(concernsGantt(GANTT, { issueId: null, projectId: null })).toBe(false);
    expect(concernsGantt(GANTT, {})).toBe(false);
  });
});

/** A real-time stream the test drives. */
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

/** The member signed in: Lucas, account a1. */
const SESSION = {
  account: { id: 'a1', email: 'lucas@acme.example', displayName: 'Lucas Bernard', locale: null, tenantRole: 'member' },
  stage: 'complete',
  csrfToken: 'csrf',
  expiresAt: '2026-11-20T09:00:00Z',
};

describe('the Gantt screen', () => {
  async function open(url: string, last: string | null = null) {
    const source = new FakeSource();
    localStorage.clear();
    if (last) localStorage.setItem(LAST_QUERY_KEY, last);
    TestBed.configureTestingModule({
      providers: [
        provideRouter([{ path: 'gantt', component: GanttPage }], withComponentInputBinding()),
        provideApi(),
        provideHttpClientTesting(),
        provideI18nTesting(),
        provideMaterialDefaults(),
        { provide: EVENT_SOURCE, useValue: () => source },
      ],
    });
    const http = TestBed.inject(HttpTestingController);
    const settle = async () => {
      for (let i = 0; i < 4; i++) {
        await new Promise((resolve) => setTimeout(resolve, 20));
        for (const asked of http.match((r) => r.url === '/api/v1/search/suggestions')) {
          asked.flush({ from: 0, to: 0, suggestions: [] });
        }
        TestBed.tick();
      }
    };
    const answered = async (body: object | null, status = 200): Promise<TestRequest> => {
      let request: TestRequest | undefined;
      for (let i = 0; i < 50 && !request; i++) {
        [request] = http.match((r) => r.url === '/api/v1/gantt' && r.method === 'POST');
        if (!request) await new Promise((resolve) => setTimeout(resolve, 20));
      }
      if (!request) throw new Error('no Gantt request');
      request.flush(body, { status, statusText: status < 400 ? 'OK' : 'Error' });
      await settle();
      return request;
    };
    const signedIn = TestBed.inject(AuthService).load();
    for (let i = 0; i < 50; i++) {
      const [session] = http.match((r) => r.url === '/api/v1/auth/session');
      if (session) {
        session.flush(SESSION);
        break;
      }
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    await signedIn;
    TestBed.inject(Realtime).start();
    const harness = await RouterTestingHarness.create();
    await harness.navigateByUrl(url);
    await settle();
    const page = () => document.body.querySelector('app-gantt-page')!;
    const text = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, ' ').trim();
    const texts = (selector: string) => Array.from(page().querySelectorAll(selector)).map((e) => text(e));
    const field = () => page().querySelector('textarea') as HTMLTextAreaElement;
    const click = async (element: Element | null | undefined) => {
      (element as HTMLElement).click();
      await settle();
    };
    /** Drops a bar as the timeline would. */
    const drop = async (drag: GanttDrag) => {
      const timeline = harness.routeDebugElement!.query(By.directive(GanttTimeline)).componentInstance as GanttTimeline;
      timeline.rescheduled.emit(drag);
      await settle();
    };
    /** Draws a dependency as the timeline would. */
    const drawLink = async (from: number, to: number) => {
      timeline().linked.emit({ from, to });
      await settle();
    };
    const timeline = () => harness.routeDebugElement!.query(By.directive(GanttTimeline)).componentInstance as GanttTimeline;
    /** The request to `url` and `method`, waited for. */
    const asked = async (url: string, method = 'POST'): Promise<TestRequest> => {
      let request: TestRequest | undefined;
      for (let i = 0; i < 50 && !request; i++) {
        [request] = http.match((r) => r.url === url && r.method === method);
        if (!request) await new Promise((resolve) => setTimeout(resolve, 20));
      }
      if (!request) throw new Error(`no request to ${url}`);
      return request;
    };
    return { http, settle, answered, page, text, texts, field, click, drop, drawLink, timeline, asked, source };
  }

  const PROGRAM = 'project IN descendantsOf("PROG-MODSI") ORDER BY start';
  const url = (query: string, more = '') => `/gantt?q=${encodeURIComponent(query)}${more}`;

  it('runs the query of the address and shows each project above its tickets, beside the timeline', async () => {
    const { answered, page, text, texts, field } = await open(url(PROGRAM));
    const request = await answered(GANTT);
    expect(request.request.body).toEqual({ query: PROGRAM });
    expect(field().value).toBe(PROGRAM);
    expect(text(page().querySelector('h1'))).toBe('Gantt');
    expect(text(page().querySelector('.subtitle'))).toMatch(/^2 projects · 4 tickets · today: /);

    expect(texts('.head [role="columnheader"]')).toEqual(['Key', 'Title', 'Start', 'End', 'Assignee']);
    const lines = Array.from(page().querySelectorAll('.body [role="row"]'));
    expect(lines.map((line) => text(line.querySelector('.key')))).toEqual(['PLAT', 'PLAT-142', 'PLAT-150', 'PLAT-160', 'CRM', 'CRM-224']);
    expect(lines.map((line) => line.getAttribute('aria-rowindex'))).toEqual(['2', '3', '4', '5', '6', '7']);
    // A grid (L12-US05): the keys move from row to row.
    expect(page().querySelector('[role="grid"]')?.getAttribute('aria-rowcount')).toBe('7');
    expect(lines[0].classList.contains('group')).toBe(true);
    expect(lines[0].querySelector('a')?.getAttribute('href')).toBe('/nodes/p-plat');
    expect(text(lines[0].querySelector('.summary'))).toBe('Identity platform');
    expect(lines[1].querySelector('a')?.getAttribute('href')).toBe('/issues/PLAT-142');
    expect(text(lines[1].querySelector('.summary'))).toBe('Migrate the authentication');
    expect(Array.from(lines[1].querySelectorAll('.date')).map((cell) => text(cell))).toEqual(['Nov 9', 'Dec 4']);
    expect(text(lines[1].querySelector('.assignee'))).toContain('Lucas Bernard');
    // A milestone says so to screen readers; nobody assigned reads so.
    expect(lines[2].classList.contains('milestone')).toBe(true);
    expect(text(lines[2].querySelector('.summary'))).toBe('diamondMilestone: OIDC in acceptance');
    expect(text(lines[2].querySelector('.assignee'))).toContain('Unassigned');
    // Each line beside its row of the timeline.
    expect(lines.map((line) => (line as HTMLElement).style.top)).toEqual(['0px', '36px', '72px', '108px', '144px', '180px']);
    expect(page().querySelector('ui-gantt-timeline .scroller')?.getAttribute('aria-label')).toBe('Timeline');
    expect(page().querySelector('.truncated')).toBeNull();
    expect(localStorage.getItem(LAST_QUERY_KEY)).toBe(PROGRAM);
    expect(await axeViolations(page())).toEqual([]);
  });

  it('keeps the scale in the address, the week by default', async () => {
    const { answered, page, click, settle } = await open(url(PROGRAM, '&scale=month'));
    await answered(GANTT);
    const checked = () => page().querySelector('.scales mat-button-toggle.mat-button-toggle-checked')?.textContent?.trim();
    expect(checked()).toBe('Month');
    await click(page().querySelector('mat-button-toggle.scale-quarter button'));
    await settle();
    expect(decodeURIComponent(TestBed.inject(Router).url)).toBe(`/gantt?q=${PROGRAM}&scale=quarter`);
    expect(checked()).toBe('Quarter');
    await click(page().querySelector('mat-button-toggle.scale-week button'));
    expect(decodeURIComponent(TestBed.inject(Router).url)).toBe(`/gantt?q=${PROGRAM}`);
    // Changing the scale runs no query again.
    expect(TestBed.inject(HttpTestingController).match((r) => r.url === '/api/v1/gantt')).toEqual([]);
  });

  it('runs a query on Enter and keeps it in the address', async () => {
    const { answered, settle, field } = await open(url(PROGRAM));
    await answered(GANTT);
    field().value = 'project = CRM';
    field().dispatchEvent(new Event('input'));
    field().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
    await settle();
    const again = await answered({ ...GANTT, projects: [GANTT.projects[1]], rows: [GANTT.rows[3]], dependencies: [] });
    expect(again.request.body).toEqual({ query: 'project = CRM' });
    expect(decodeURIComponent(TestBed.inject(Router).url)).toBe('/gantt?q=project = CRM');
  });

  it('opens on the last query run in this browser, else asks what to plan', async () => {
    const remembered = await open('/gantt', PROGRAM);
    await remembered.answered(GANTT);
    expect(decodeURIComponent(TestBed.inject(Router).url)).toBe(`/gantt?q=${PROGRAM}`);
    TestBed.resetTestingModule();

    const { page, text, http } = await open('/gantt');
    expect(text(page().querySelector('ui-empty-state'))).toContain('What do you want to plan?');
    expect(http.match((r) => r.url === '/api/v1/gantt')).toEqual([]);
    expect(await axeViolations(page())).toEqual([]);
  });

  it('shows a refused query at its position', async () => {
    const { answered, page, text, field } = await open(url('project ='));
    await answered(
      {
        type: 'urn:mlbpp:problem:query.invalid',
        title: 'The query cannot be run',
        status: 400,
        code: 'query.invalid',
        query: { reason: 'syntax', position: 9, length: 0, expected: ['a value'], found: null },
      },
      400,
    );
    expect(text(page().querySelector('#query-error[role="alert"] .reason'))).toBe('Character 10: expected a value, found the end of the query.');
    expect(field().getAttribute('aria-invalid')).toBe('true');
    expect(page().querySelector('ui-gantt-timeline')).toBeNull();
    expect(localStorage.getItem(LAST_QUERY_KEY)).toBeNull();
  });

  it('says when nothing matches, when the Gantt cannot load, and when it shows only the first tickets', async () => {
    const empty = await open(url('project = NONE'));
    await empty.answered({ ...GANTT, projects: [], rows: [], dependencies: [] });
    expect(empty.text(empty.page().querySelector('ui-empty-state'))).toContain('No ticket matches this query');
    TestBed.resetTestingModule();

    const failed = await open(url(PROGRAM));
    await failed.answered({ status: 500, code: 'internal' }, 500);
    expect(failed.page().querySelector('ui-error-state')).not.toBeNull();
    await failed.click(failed.page().querySelector('ui-error-state button'));
    await failed.answered(GANTT);
    expect(failed.page().querySelector('ui-gantt-timeline')).not.toBeNull();
    TestBed.resetTestingModule();

    const truncated = await open(url(PROGRAM));
    await truncated.answered({ ...GANTT, truncated: true });
    expect(truncated.text(truncated.page().querySelector('.truncated[role="status"]'))).toBe(
      'warning Only the first 5,000 tickets are shown: refine the query to see the others.',
    );
  });

  /** PLAT-142 (row 1, 9 Nov – 4 Dec) moved a week later. */
  const MOVED: GanttDrag = {
    row: 1,
    mode: 'move',
    from: { start: dayOf('2026-11-09'), end: dayOf('2026-12-04') },
    to: { start: dayOf('2026-11-16'), end: dayOf('2026-12-11') },
    days: 7,
  };
  const RESCHEDULE = '/api/v1/issues/i1/reschedule';
  const PREVIEW = '/api/v1/issues/i1/reschedule-preview';
  const dialog = () => document.body.querySelector('app-reschedule-dialog');

  it('saves a bar dropped with the version read, and follows it at once', async () => {
    const { answered, page, text, drop, asked, http, settle } = await open(url(PROGRAM));
    // PLAT-160 has no dependency: nothing to read again.
    await answered(GANTT);
    await drop({ ...MOVED, row: 3, from: { start: null, end: null }, to: { start: dayOf('2026-11-16'), end: null } });
    (await asked('/api/v1/issues/i3/reschedule')).flush({ id: 'i3', startDate: '2026-11-16', dueDate: null, version: 2 });
    await settle();
    expect(http.match((r) => r.url === '/api/v1/gantt')).toEqual([]);

    await drop(MOVED);
    expect(dialog()).toBeNull();
    const request = await asked(RESCHEDULE);
    expect(request.request.headers.get('If-Match')).toBe('"1"');
    expect(request.request.body).toEqual({ startDate: '2026-11-16', dueDate: '2026-12-11', shift: 'none', force: false });
    request.flush({ id: 'i1', startDate: '2026-11-16', dueDate: '2026-12-11', version: 2 });
    await settle();
    const line = page().querySelectorAll('.body [role="row"]')[1];
    expect(Array.from(line.querySelectorAll('.date')).map((cell) => text(cell))).toEqual(['Nov 16', 'Dec 11']);
    expect(text(page().querySelector('.notice[role="status"]'))).toBe('PLAT-142 rescheduled.');
    // Its dependencies may be met or not now: the chart read again.
    const reread = await answered(withTicket(GANTT, 'i1', { startDate: '2026-11-16', dueDate: '2026-12-11' }, 2));
    expect(reread.request.body).toEqual({ query: PROGRAM });

    // The next drop sends the new version.
    await drop({ ...MOVED, from: MOVED.to, to: { start: dayOf('2026-11-17'), end: dayOf('2026-12-11') }, mode: 'start', days: 0 });
    const next = await asked(RESCHEDULE);
    expect(next.request.headers.get('If-Match')).toBe('"2"');
    expect(next.request.body).toMatchObject({ startDate: '2026-11-17', shift: 'none' });
    next.flush({ id: 'i1', startDate: '2026-11-17', dueDate: '2026-12-11', version: 3 });
  });

  it('puts the bar back when the save is refused, and loads a ticket changed meanwhile', async () => {
    const { answered, page, text, drop, asked, timeline } = await open(url(PROGRAM));
    await answered(GANTT);
    const opened = vi.spyOn(timeline(), 'scrollToDay');
    await drop(MOVED);
    (await asked(RESCHEDULE)).flush(
      { type: 'urn:mlbpp:problem:precondition_failed', status: 412, code: 'precondition_failed' },
      { status: 412, statusText: 'Precondition Failed' },
    );
    // Changed by someone else (L12-US06): said so, the chart read again in place.
    await answered(GANTT);
    expect(text(page().querySelector('.notice.error[role="status"]'))).toBe(
      'PLAT-142 was changed by someone else meanwhile: the Gantt shows it as it is now. Move it again if needed.',
    );
    expect(opened).not.toHaveBeenCalled();
    const line = page().querySelectorAll('.body [role="row"]')[1];
    expect(Array.from(line.querySelectorAll('.date')).map((cell) => text(cell))).toEqual(['Nov 9', 'Dec 4']);
  });

  it('asks how the assignments follow a ticket moved, previews them and saves the choice', async () => {
    const { answered, drop, asked, text, settle } = await open(url(PROGRAM));
    await answered({ ...GANTT, rows: [{ ...GANTT.rows[0], assignmentCount: 2 }, ...GANTT.rows.slice(1)] });
    await drop(MOVED);
    expect(dialog()).not.toBeNull();
    const first = await asked(PREVIEW);
    expect(first.request.body).toEqual({ startDate: '2026-11-16', dueDate: '2026-12-11', shift: 'calendar_days' });
    first.flush({
      offsetDays: 7,
      assignmentCount: 2,
      canShift: true,
      assignments: [
        { assignmentId: 'a1', resourceId: 'r1', resourceName: 'Nathan Roux', start: '2026-11-09', end: '2026-11-13', newStart: '2026-11-16', newEnd: '2026-11-20' },
      ],
      overloads: [],
      mode: 'blocking',
      blocked: false,
      forceable: false,
    });
    await settle();
    expect(text(dialog()?.querySelector('h2'))).toBe('Move PLAT-142');
    expect(text(dialog()?.querySelector('.moved li'))).toBe('Nathan Roux: Nov 9 – Nov 13 → Nov 16 – Nov 20');
    expect(await axeViolations(dialog()!)).toEqual([]);

    // Working days: previewed again, then saved with them.
    (dialog()?.querySelectorAll('mat-button-toggle button')[1] as HTMLElement).click();
    await settle();
    const second = await asked(PREVIEW);
    expect(second.request.body).toMatchObject({ shift: 'working_days' });
    second.flush({ offsetDays: 7, assignmentCount: 2, canShift: true, assignments: [], overloads: [], mode: 'blocking', blocked: false, forceable: false });
    await settle();
    (dialog()?.querySelector('button.save') as HTMLElement).click();
    await settle();
    const saved = await asked(RESCHEDULE);
    expect(saved.request.body).toEqual({ startDate: '2026-11-16', dueDate: '2026-12-11', shift: 'working_days', force: false });
    saved.flush({ id: 'i1', startDate: '2026-11-16', dueDate: '2026-12-11', version: 2 });
    await settle();
    expect(dialog()).toBeNull();
  });

  it('shows the overload by resource, forces it when allowed, and saves nothing when cancelled', async () => {
    const { answered, drop, asked, text, settle, http } = await open(url(PROGRAM));
    await answered({ ...GANTT, rows: [{ ...GANTT.rows[0], assignmentCount: 1 }, ...GANTT.rows.slice(1)] });
    await drop(MOVED);
    (await asked(PREVIEW)).flush({
      offsetDays: 7,
      assignmentCount: 1,
      canShift: true,
      assignments: [],
      overloads: [
        { date: '2026-11-18', plannedMinutes: 480, availableMinutes: 420, limitMinutes: 420, resourceId: 'r1', resourceName: 'Nathan Roux' },
      ],
      mode: 'blocking',
      blocked: true,
      forceable: true,
    });
    await settle();
    expect(text(dialog()?.querySelector('.message.error[role="alert"] .overloads li'))).toBe(
      'Nathan Roux — Wed, Nov 18: 8 h planned for 7 h available (+1 h)',
    );
    expect((dialog()?.querySelector('button.save') as HTMLButtonElement).disabled).toBe(true);
    (dialog()?.querySelector('button.force') as HTMLElement).click();
    await settle();
    const forced = await asked(RESCHEDULE);
    expect(forced.request.body).toMatchObject({ shift: 'calendar_days', force: true });
    forced.flush({ id: 'i1', startDate: '2026-11-16', dueDate: '2026-12-11', version: 2 });
    await settle();

    // Cancelled: nothing sent.
    await drop({ ...MOVED, from: MOVED.to, to: { start: dayOf('2026-11-23'), end: dayOf('2026-12-18') } });
    (await asked(PREVIEW)).flush({ offsetDays: 7, assignmentCount: 1, canShift: false, assignments: [], overloads: [], mode: 'blocking', blocked: false, forceable: false });
    await settle();
    expect(text(dialog()?.querySelector('.cannot-shift'))).toContain('only the dates will change');
    (dialog()?.querySelector('button.cancel') as HTMLElement).click();
    await settle();
    expect(dialog()).toBeNull();
    expect(http.match((r) => r.url === RESCHEDULE)).toEqual([]);
  });

  it('lists the dependencies not met above the chart', async () => {
    const { answered, page, text, texts } = await open(url(PROGRAM));
    await answered(GANTT);
    const banner = page().querySelector('section.violations')!;
    expect(text(banner.querySelector('h2'))).toBe('warning 1 dependency not met');
    expect(texts('.violation')).toEqual([
      'CRM-224 Ticket CRM-224 starts on Dec 14, before Dec 17: the earliest after PLAT-150 (lag +5).',
    ]);
    expect(banner.querySelector('.violation a')?.getAttribute('href')).toBe('/issues/CRM-224');
    expect(await axeViolations(banner)).toEqual([]);
    TestBed.resetTestingModule();

    // Many: the first fifty listed.
    const many = await open(url(PROGRAM));
    const dependencies = Array.from({ length: 52 }, (_, i) => ({ ...GANTT.dependencies[1], id: `v${i}` }));
    await many.answered({ ...GANTT, dependencies });
    expect(many.text(many.page().querySelector('.violations h2'))).toBe('warning 52 dependencies not met');
    expect(many.page().querySelectorAll('.violation')).toHaveLength(50);
    expect(many.text(many.page().querySelector('.violations-more'))).toBe('And 2 more, not listed.');
    TestBed.resetTestingModule();

    const met = await open(url(PROGRAM));
    await met.answered({ ...GANTT, dependencies: [GANTT.dependencies[0]] });
    expect(met.page().querySelector('.violations')).toBeNull();
  });

  const lagDialog = () => document.body.querySelector('app-dependency-lag-dialog');

  it('saves a dependency drawn with the lag asked, then reads the chart again in place', async () => {
    const { answered, page, text, drawLink, timeline, asked, settle } = await open(url(PROGRAM));
    await answered(GANTT);
    const opened = vi.spyOn(timeline(), 'scrollToDay');
    // PLAT-142 (row 1) onto PLAT-160 (row 3).
    await drawLink(1, 3);
    expect(text(lagDialog()?.querySelector('h2'))).toBe('New dependency');
    expect(text(lagDialog()?.querySelector('.note'))).toBe(
      'PLAT-160 Ticket PLAT-160 starts once PLAT-142 Migrate the authentication is finished, after the lag.',
    );
    expect(await axeViolations(lagDialog()!)).toEqual([]);
    const lag = lagDialog()?.querySelector('input.lag') as HTMLInputElement;
    expect(lag.value).toBe('0');
    lag.value = '2';
    lag.dispatchEvent(new Event('input'));
    (lagDialog()?.querySelector('button.confirm') as HTMLElement).click();
    await settle();
    const saved = await asked('/api/v1/issues/i1/links');
    expect(saved.request.body).toEqual({ relation: 'blocks', issue: 'i3', lagDays: 2 });
    saved.flush({ id: 'l9', relation: 'blocks', lagDays: 2, issue: {} }, { status: 201, statusText: 'Created' });
    await settle();
    expect(lagDialog()).toBeNull();
    expect(text(page().querySelector('.notice[role="status"]'))).toBe('Dependency PLAT-142 → PLAT-160 added.');
    // Read again, in place: the timeline stays on its days.
    const reread = await answered({
      ...GANTT,
      dependencies: [...GANTT.dependencies, { id: 'l9', predecessorId: 'i1', successorId: 'i3', lagDays: 2, earliestStart: '2026-12-08', violated: false }],
    });
    expect(reread.request.body).toEqual({ query: PROGRAM });
    expect(timeline().links()).toContainEqual({ from: 1, to: 3, violated: false });
    expect(opened).not.toHaveBeenCalled();
  });

  it('says in the dialog why a dependency is refused, and saves nothing when cancelled', async () => {
    const { answered, page, text, drawLink, asked, settle, http } = await open(url(PROGRAM));
    await answered(GANTT);
    await drawLink(2, 1);
    (lagDialog()?.querySelector('button.confirm') as HTMLElement).click();
    await settle();
    (await asked('/api/v1/issues/i2/links')).flush(
      { type: 'urn:mlbpp:problem:issue_link.cycle', status: 409, code: 'issue_link.cycle' },
      { status: 409, statusText: 'Conflict' },
    );
    await settle();
    expect(text(lagDialog()?.querySelector('[role="alert"]'))).toBe(
      'This dependency would close a cycle: a ticket would end up waiting for itself.',
    );
    (lagDialog()?.querySelector('button[mat-dialog-close]') as HTMLElement).click();
    await settle();
    expect(lagDialog()).toBeNull();
    expect(text(page().querySelector('.notice'))).toBe('');
    expect(http.match((r) => r.url === '/api/v1/gantt')).toEqual([]);
  });

  /** The rows of the grid, and a key pressed where the focus is. */
  function keyboard(page: () => Element, settle: () => Promise<void>) {
    const rows = () => Array.from(page().querySelectorAll<HTMLElement>('.body [role="row"]'));
    const press = async (key: string, init: KeyboardEventInit = {}) => {
      const target = (document.activeElement as HTMLElement | null) ?? document.body;
      target.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init }));
      await settle();
    };
    const focus = async (index: number) => {
      rows()[index].focus();
      await settle();
    };
    return { rows, press, focus };
  }

  /** Waits for a dialog's closing animation. */
  const closed = async (settle: () => Promise<void>) => {
    await new Promise((resolve) => setTimeout(resolve, 100));
    await settle();
  };

  it('moves from row to row with the keys, each row read with its dates, assignee and dependencies', async () => {
    const { answered, page, text, settle, timeline } = await open(url(PROGRAM));
    await answered(GANTT);
    const { rows, press, focus } = keyboard(page, settle);
    // One stop in the tab order: the first row; the keys described.
    expect(rows().map((row) => row.getAttribute('tabindex'))).toEqual(['0', '-1', '-1', '-1', '-1', '-1']);
    expect(page().querySelector('[role="grid"]')?.getAttribute('aria-describedby')).toBe('gantt-keys-hint');
    expect(text(page().querySelector('#gantt-keys-hint'))).toMatch(/^Up and down arrows: another ticket\./);
    expect(rows()[0].getAttribute('aria-label')).toBe('PLAT, project Identity platform, from Nov 2 to Dec 18');
    expect(rows()[2].getAttribute('aria-label')).toBe(
      'PLAT-150, Milestone: OIDC in acceptance, on Dec 9, unassigned, waits for PLAT-142, CRM-224 wait for it',
    );
    expect(rows()[3].getAttribute('aria-label')).toBe('PLAT-160, Ticket PLAT-160, no dates, assigned to Lucas Bernard');
    expect(rows()[5].getAttribute('aria-label')).toBe(
      'CRM-224, Ticket CRM-224, from Dec 14 to Jan 22, assigned to Lucas Bernard, waits for PLAT-150, a dependency is not met',
    );

    await focus(0);
    await press('ArrowDown');
    expect(document.activeElement).toBe(rows()[1]);
    expect(rows().map((row) => row.getAttribute('tabindex'))).toEqual(['-1', '0', '-1', '-1', '-1', '-1']);
    // The timeline outlines the row focused.
    expect(timeline().focusRow()).toBe(1);
    await press('End');
    expect(document.activeElement).toBe(rows()[5]);
    await press('ArrowDown');
    expect(document.activeElement).toBe(rows()[5]);
    await press('Home');
    expect(document.activeElement).toBe(rows()[0]);
    await press('ArrowUp');
    expect(document.activeElement).toBe(rows()[0]);
    // With a modifier, the key is the browser's.
    const back = new KeyboardEvent('keydown', { key: 'ArrowLeft', altKey: true, bubbles: true, cancelable: true });
    rows()[0].dispatchEvent(back);
    expect(back.defaultPrevented).toBe(false);

    // "?": the shortcuts, documented.
    await press('?');
    const shortcuts = () => document.body.querySelector('app-gantt-shortcuts-dialog');
    expect(text(shortcuts()?.querySelector('h2'))).toBe('Keyboard shortcuts');
    expect(shortcuts()?.querySelectorAll('.shortcut')).toHaveLength(10);
    expect(text(shortcuts()?.querySelector('.shortcut kbd'))).toBe('↑ ↓');
    expect(text(shortcuts()?.querySelector('.shortcut dd'))).toBe('The previous or next ticket');
    expect(await axeViolations(shortcuts()!)).toEqual([]);
    (shortcuts()?.querySelector('button[mat-dialog-close]') as HTMLElement).click();
    await closed(settle);
    expect(shortcuts()).toBeNull();
    // Also from the button above the chart.
    (page().querySelector('button.shortcuts') as HTMLElement).click();
    await settle();
    expect(shortcuts()).not.toBeNull();
    expect(await axeViolations(page())).toEqual([]);
  });

  it('previews a move with the arrows, saves it on Enter and puts it back on Escape', async () => {
    const { answered, page, text, settle, timeline, asked } = await open(url(PROGRAM));
    await answered(GANTT);
    const { rows, press, focus } = keyboard(page, settle);
    const preview = vi.spyOn(timeline(), 'preview');
    const announced = () => text(page().querySelector('.announcement[aria-live="polite"]'));

    // PLAT-142, two days later: a preview only.
    await focus(1);
    await press('ArrowRight');
    await press('ArrowRight');
    expect(preview).toHaveBeenLastCalledWith(
      expect.objectContaining({ row: 1, mode: 'move', to: { start: dayOf('2026-11-11'), end: dayOf('2026-12-06') } }),
    );
    expect(announced()).toBe('PLAT-142 from Nov 11 to Dec 6: Enter to save, Escape to cancel.');
    await press('Escape');
    expect(preview).toHaveBeenLastCalledWith(null);
    expect(announced()).toBe('PLAT-142 put back.');

    // Its end a day earlier, then saved: as a drop would.
    await press('ArrowLeft', { shiftKey: true });
    expect(preview).toHaveBeenLastCalledWith(
      expect.objectContaining({ row: 1, mode: 'end', to: { start: dayOf('2026-11-09'), end: dayOf('2026-12-03') } }),
    );
    await press('Enter');
    const saved = await asked(RESCHEDULE);
    expect(saved.request.headers.get('If-Match')).toBe('"1"');
    expect(saved.request.body).toEqual({ startDate: '2026-11-09', dueDate: '2026-12-03', shift: 'none', force: false });
    saved.flush({ id: 'i1', startDate: '2026-11-09', dueDate: '2026-12-03', version: 2 });
    await settle();
    expect(text(page().querySelector('.notice[role="status"]'))).toBe('PLAT-142 rescheduled.');
    expect(Array.from(rows()[1].querySelectorAll('.date')).map((cell) => text(cell))).toEqual(['Nov 9', 'Dec 3']);
    // Its dependencies: the chart read again.
    await answered(withTicket(GANTT, 'i1', { startDate: '2026-11-09', dueDate: '2026-12-03' }, 2));

    // A move previewed is put back when the focus leaves its row.
    await press('ArrowRight');
    await press('ArrowDown');
    expect(preview).toHaveBeenLastCalledWith(null);

    // Neither a project's ticket the reader may not edit, nor one without dates.
    preview.mockClear();
    await focus(5);
    await press('ArrowRight');
    expect(announced()).toBe('CRM-224 cannot be changed here.');
    await focus(3);
    await press('ArrowRight');
    expect(announced()).toBe('PLAT-160 has no dates to move: give it some on the ticket or in the table view.');
    expect(preview).not.toHaveBeenCalled();

    // Enter with nothing moved opens the ticket, or the project.
    const navigate = vi.spyOn(TestBed.inject(Router), 'navigate').mockResolvedValue(true);
    await press('Enter');
    expect(navigate).toHaveBeenCalledWith(['/issues', 'PLAT-160']);
    await focus(0);
    await press('Enter');
    expect(navigate).toHaveBeenCalledWith(['/nodes', 'p-plat']);
  });

  const dependencies = () => document.body.querySelector('app-gantt-dependencies-dialog');

  it('lists, adds and removes the dependencies of a ticket from the keyboard', async () => {
    const { answered, page, text, texts, settle, asked, http } = await open(url(PROGRAM));
    await answered(GANTT);
    const { press, focus } = keyboard(page, settle);
    await focus(2);
    await press('d');
    const within = (selector: string) => Array.from(dependencies()?.querySelectorAll(selector) ?? []).map((e) => text(e));
    expect(text(dependencies()?.querySelector('h2'))).toBe('Dependencies of PLAT-150');
    expect(within('.entries.predecessor .key')).toEqual(['PLAT-142']);
    expect(within('.entries.successor .key')).toEqual(['CRM-224']);
    expect(within('.entries.successor .lag')).toEqual(['Lag: +5 working days']);
    expect(within('.entries.successor .violated')).toEqual(['Not met']);
    expect(dependencies()?.querySelector('.entries.successor button.remove')?.getAttribute('aria-label')).toBe(
      'Remove the dependency with CRM-224',
    );
    expect(await axeViolations(dependencies()!)).toEqual([]);

    // PLAT-160 added as a predecessor, a day of lag: saved at once.
    const input = dependencies()?.querySelector('input.ticket') as HTMLInputElement;
    input.focus();
    input.value = '160';
    input.dispatchEvent(new Event('input'));
    await settle();
    const options = () => Array.from(document.querySelectorAll('mat-option'));
    expect(options().map((o) => text(o))).toEqual(['PLAT-160 Ticket PLAT-160']);
    (options()[0] as HTMLElement).click();
    await settle();
    const lag = dependencies()?.querySelector('input.lag-input') as HTMLInputElement;
    lag.value = '1';
    lag.dispatchEvent(new Event('input'));
    await settle();
    (dependencies()?.querySelector('button.confirm-add') as HTMLElement).click();
    const added = await asked('/api/v1/issues/i3/links');
    expect(added.request.body).toEqual({ relation: 'blocks', issue: 'i2', lagDays: 1 });
    added.flush({ id: 'l9', relation: 'blocks', lagDays: 1, issue: {} }, { status: 201, statusText: 'Created' });
    await settle();
    expect(within('.entries.predecessor .key')).toEqual(['PLAT-142', 'PLAT-160']);

    // CRM-224 removed, once confirmed.
    (dependencies()?.querySelector('.entries.successor button.remove') as HTMLElement).click();
    await settle();
    const confirm = document.body.querySelector('ui-confirm-dialog')!;
    expect(text(confirm.querySelector('h2'))).toBe('Remove this dependency?');
    (confirm.querySelector('button[matButton="filled"]') as HTMLElement).click();
    await closed(settle);
    const removed = await asked('/api/v1/issues/i2/links/l2', 'DELETE');
    removed.flush(null, { status: 204, statusText: 'No Content' });
    await settle();
    expect(dependencies()?.querySelector('.entries.successor')).toBeNull();
    expect(text(dependencies()?.querySelector('[aria-labelledby="deps-successor"] .empty'))).toBe('None.');

    // Closed: the chart read again, the focus back on its row, which follows
    // its ticket when the projects come in another order (CRM first now).
    (dependencies()?.querySelector('button.done') as HTMLElement).click();
    await closed(settle);
    expect(dependencies()).toBeNull();
    const reread = await answered({ ...GANTT, projects: [GANTT.projects[1], GANTT.projects[0]] });
    expect(reread.request.body).toEqual({ query: PROGRAM });
    const focusable = () => page().querySelector('.body [role="row"][tabindex="0"]');
    expect(texts('.body [role="row"] .key')).toEqual(['CRM', 'CRM-224', 'PLAT', 'PLAT-142', 'PLAT-150', 'PLAT-160']);
    expect(text(focusable()?.querySelector('.key'))).toBe('PLAT-150');
    expect(document.activeElement).toBe(focusable());

    // Closed with nothing changed: nothing read again; a project has none.
    await focus(4);
    await press('ContextMenu');
    expect(dependencies()).not.toBeNull();
    dependencies()!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    await closed(settle);
    expect(dependencies()).toBeNull();
    expect(http.match((r) => r.url === '/api/v1/gantt')).toEqual([]);
    await focus(0);
    await press('F10', { shiftKey: true });
    expect(dependencies()).toBeNull();
  });

  it('shows the Gantt as a table, in the address, its dates changed as a resize would', async () => {
    const { answered, page, text, texts, settle, asked, click } = await open(url(PROGRAM, '&view=table'));
    // PLAT-150 two working days after PLAT-142, not met; only the first rows are in view.
    await answered({
      ...GANTT,
      dependencies: [{ ...GANTT.dependencies[0], lagDays: 2, earliestStart: '2026-12-10', violated: true }, GANTT.dependencies[1]],
    });
    const table = () => page().querySelector('app-gantt-table');
    expect(table()).not.toBeNull();
    expect(page().querySelector('ui-gantt-timeline')).toBeNull();
    expect(page().querySelector('.scales')).toBeNull();
    expect(page().querySelector('.display mat-button-toggle.mat-button-toggle-checked')?.textContent?.trim()).toBe('Table');
    expect(table()?.querySelector('cdk-virtual-scroll-viewport')?.getAttribute('aria-label')).toBe('Tickets of the Gantt, as a table');
    expect(texts('app-gantt-table th')).toEqual(['Key', 'Title', 'Start', 'End', 'Assignee', 'Predecessors (lag)', 'Dependencies']);
    // Virtualized: the rows in view drawn, all counted.
    expect(table()?.querySelector('table')?.getAttribute('aria-rowcount')).toBe('7');
    const rows = () => Array.from(table()?.querySelectorAll('tr.mat-mdc-row') ?? []);
    expect(rows().map((row) => text(row.querySelector('.key')))).toEqual(['PLAT', 'PLAT-142', 'PLAT-150', 'PLAT-160']);
    expect(rows().map((row) => row.getAttribute('aria-rowindex'))).toEqual(['2', '3', '4', '5']);
    expect(rows().map((row) => text(row.querySelector('.predecessors')))).toEqual(['', '', 'PLAT-142 (+2 d)', '']);
    expect(text(rows()[2].querySelector('.violation'))).toBe('warning Not met: earliest Dec 10, 2026');
    expect(text(rows()[1].querySelector('.violation'))).toBe('');
    // Dates the reader may change: a picker each; a project's read only.
    expect(rows()[1].querySelector('input.date-input')?.getAttribute('aria-label')).toBe('Start of PLAT-142');
    expect(rows()[1].querySelector('.due-date input')?.getAttribute('aria-label')).toBe('End of PLAT-142');
    expect(rows()[0].querySelector('input.date-input')).toBeNull();
    expect(text(rows()[0].querySelector('.start-date'))).toBe('Nov 2, 2026');
    expect(await axeViolations(page())).toEqual([]);

    // PLAT-142 starts later: its start only, with the version read.
    const start = rows()[1].querySelector('.start-date input') as HTMLInputElement;
    start.value = '11/12/2026';
    start.dispatchEvent(new Event('input'));
    // What is typed stays while the page checks for changes, until the field is left.
    await settle();
    expect(start.value).toBe('11/12/2026');
    start.dispatchEvent(new Event('change'));
    await settle();
    const saved = await asked(RESCHEDULE);
    expect(saved.request.headers.get('If-Match')).toBe('"1"');
    expect(saved.request.body).toEqual({ startDate: '2026-11-12', dueDate: '2026-12-04', shift: 'none', force: false });
    saved.flush({ id: 'i1', startDate: '2026-11-12', dueDate: '2026-12-04', version: 2 });
    await settle();
    expect(text(page().querySelector('.notice[role="status"]'))).toBe('PLAT-142 rescheduled.');
    await answered(withTicket(GANTT, 'i1', { startDate: '2026-11-12', dueDate: '2026-12-04' }, 2));

    // Back to the chart: the address says so.
    await click(page().querySelector('.display mat-button-toggle.display-chart button'));
    expect(decodeURIComponent(TestBed.inject(Router).url)).toBe(`/gantt?q=${PROGRAM}`);
    expect(table()).toBeNull();
    expect(page().querySelector('ui-gantt-timeline')).not.toBeNull();
    await click(page().querySelector('.display mat-button-toggle.display-table button'));
    expect(decodeURIComponent(TestBed.inject(Router).url)).toBe(`/gantt?q=${PROGRAM}&view=table`);
  });

  /** Lets the burst of signals end. */
  const burstEnded = () => new Promise((resolve) => setTimeout(resolve, LIVE_DELAY_MS + 150));
  const signal = (issueId: string, projectId: string, actorId = 'a9', kind = 'issue.updated') => ({
    topic: 'issue',
    kind,
    issueId,
    issueKey: issueId.toUpperCase(),
    projectId,
    actorId,
  });

  it('follows the changes made elsewhere: read again in place once a burst has ended, other members’ said', { timeout: 20_000 }, async () => {
    const { answered, page, text, texts, settle, http, timeline, source } = await open(url(PROGRAM));
    await answered(GANTT);
    const opened = vi.spyOn(timeline(), 'scrollToDay');
    const said = () => text(page().querySelector('.announcement[aria-live="polite"]'));
    const gantts = () => http.match((r) => r.url === '/api/v1/gantt');

    // Elsewhere, or notifications: nothing read.
    source.emit('issue', signal('ops-1', 'p-ops'));
    source.emit('notifications');
    await burstEnded();
    await settle();
    expect(gantts()).toEqual([]);

    // Lucas's own change in another tab: read again, not said.
    source.emit('issue', signal('i1', 'p-plat', 'a1'));
    await burstEnded();
    await answered(GANTT);
    expect(said()).toBe('');

    // Others: PLAT-142 rescheduled and CRM-225 created, one burst, one read.
    source.emit('issue', signal('i1', 'p-plat'));
    source.emit('issue', signal('i5', 'p-crm', 'a9', 'issue.created'));
    await burstEnded();
    const reread = await answered({
      ...withTicket(GANTT, 'i1', { startDate: '2026-11-16', dueDate: '2026-12-11' }, 2),
      rows: [
        ...withTicket(GANTT, 'i1', { startDate: '2026-11-16', dueDate: '2026-12-11' }, 2).rows,
        ticket('i5', 'CRM-225', 'p-crm', ['2027-01-04', '2027-01-15']),
      ],
    });
    expect(reread.request.body).toEqual({ query: PROGRAM });
    await burstEnded();
    expect(gantts()).toEqual([]);
    expect(texts('.body [role="row"] .key')).toEqual(['PLAT', 'PLAT-142', 'PLAT-150', 'PLAT-160', 'CRM', 'CRM-224', 'CRM-225']);
    expect(Array.from(page().querySelectorAll('.body [role="row"]')[1].querySelectorAll('.date')).map((c) => text(c))).toEqual([
      'Nov 16',
      'Dec 11',
    ]);
    expect(said()).toBe('The Gantt was updated with other members’ changes.');
    expect(opened).not.toHaveBeenCalled();

    // Too far behind: everything read again.
    source.emit('resync');
    await burstEnded();
    await answered(GANTT);
  });

  it('waits for a gesture to end before reading again, and reports a save racing a change made elsewhere', { timeout: 20_000 }, async () => {
    const { answered, page, text, settle, http, timeline, source, asked } = await open(url(PROGRAM));
    await answered(GANTT);
    const gantts = () => http.match((r) => r.url === '/api/v1/gantt');
    const rows = () => Array.from(page().querySelectorAll<HTMLElement>('.body [role="row"]'));
    const press = async (key: string) => {
      (document.activeElement as HTMLElement).dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }));
      await settle();
    };

    // A bar being dragged: the change waits, then is read.
    const busy = vi.spyOn(timeline(), 'busy').mockReturnValue(true);
    source.emit('issue', signal('i4', 'p-crm'));
    await burstEnded();
    await settle();
    expect(gantts()).toEqual([]);
    busy.mockReturnValue(false);
    await burstEnded();
    await answered(GANTT);

    // PLAT-142 moved with the keys while someone else changes it: nothing
    // read until Enter, whose save carries the version read and is refused.
    rows()[1].focus();
    await settle();
    await press('ArrowRight');
    source.emit('issue', signal('i1', 'p-plat'));
    await burstEnded();
    await settle();
    expect(gantts()).toEqual([]);
    await press('Enter');
    const saved = await asked(RESCHEDULE);
    expect(saved.request.headers.get('If-Match')).toBe('"1"');
    saved.flush(
      { type: 'urn:mlbpp:problem:precondition_failed', status: 412, code: 'precondition_failed' },
      { status: 412, statusText: 'Precondition Failed' },
    );
    await settle();
    expect(text(page().querySelector('.notice.error[role="status"]'))).toBe(
      'PLAT-142 was changed by someone else meanwhile: the Gantt shows it as it is now. Move it again if needed.',
    );
    // Read once, as it is now; the change waiting is in it.
    await answered(withTicket(GANTT, 'i1', { startDate: '2026-11-23', dueDate: '2026-12-18' }, 2));
    await burstEnded();
    expect(gantts()).toEqual([]);
    expect(Array.from(rows()[1].querySelectorAll('.date')).map((c) => text(c))).toEqual(['Nov 23', 'Dec 18']);
  });
});
