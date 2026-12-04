/**
 * Tests of the multi-project Gantt (L12-US02): its rows and dependencies
 * from the API's answer, the query of a node's Gantt, the scale of the
 * address; then the screen, the API mocked at the HTTP level and the real
 * translations: the query of the address run, projects and tickets in the
 * table beside the timeline, milestones, the scale in the address, the last
 * query remembered, a refused query, an empty, a failed and a truncated
 * Gantt, and accessibility.
 */
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { Router, provideRouter, withComponentInputBinding } from '@angular/router';
import { RouterTestingHarness } from '@angular/router/testing';
import { Gantt, GanttTicket, dayOf, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { LAST_QUERY_KEY, ganttChart, ganttQueryOf, openingDay, scaleOf } from './gantt-lines';
import { GanttPage } from './gantt-page';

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
    ...more,
  };
}

/** Two projects, PLAT (a task, a milestone, an undated task) and CRM (a task), PLAT-142 before CRM-224. */
const GANTT: Gantt = {
  projects: [
    { id: 'p-plat', key: 'PLAT', name: 'Identity platform', start: '2026-11-02', end: '2026-12-18', progress: 33 },
    { id: 'p-crm', key: 'CRM', name: 'Customer portal', start: '2026-11-16', end: '2027-01-22', progress: 0 },
  ],
  rows: [
    ticket('i1', 'PLAT-142', 'p-plat', ['2026-11-09', '2026-12-04'], { progress: 50, summary: 'Migrate the authentication' }),
    ticket('i2', 'PLAT-150', 'p-plat', [null, '2026-12-09'], { milestone: true, summary: 'OIDC in acceptance', assignee: null }),
    ticket('i3', 'PLAT-160', 'p-plat', [null, null]),
    ticket('i4', 'CRM-224', 'p-crm', ['2026-12-14', '2027-01-22']),
  ],
  dependencies: [
    { id: 'l1', predecessorId: 'i1', successorId: 'i2' },
    { id: 'l2', predecessorId: 'i2', successorId: 'i4' },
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
    expect(chart.rows).toEqual([
      { kind: 'group', start: dayOf('2026-11-02'), end: dayOf('2026-12-18'), progress: 0.33 },
      { kind: 'task', start: dayOf('2026-11-09'), end: dayOf('2026-12-04'), progress: 0.5 },
      { kind: 'milestone', start: dayOf('2026-12-09'), end: dayOf('2026-12-09') },
      { kind: 'task', start: null, end: null, progress: 0 },
      { kind: 'group', start: dayOf('2026-11-16'), end: dayOf('2027-01-22'), progress: 0 },
      { kind: 'task', start: dayOf('2026-12-14'), end: dayOf('2027-01-22'), progress: 0 },
    ]);
    // By row: PLAT-142 (1) → PLAT-150 (2) → CRM-224 (5).
    expect(chart.links).toEqual([
      { from: 1, to: 2 },
      { from: 2, to: 5 },
    ]);
  });

  it('leaves out a dependency on a ticket it does not show', () => {
    const chart = ganttChart({ ...GANTT, dependencies: [{ id: 'l3', predecessorId: 'elsewhere', successorId: 'i1' }] });
    expect(chart.links).toEqual([]);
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

  it('reads the scale of the address, the week otherwise', () => {
    expect(scaleOf('quarter')).toBe('quarter');
    expect(scaleOf('day')).toBe('day');
    expect(scaleOf(undefined)).toBe('week');
    expect(scaleOf('year')).toBe('week');
  });
});

describe('the Gantt screen', () => {
  async function open(url: string, last: string | null = null) {
    localStorage.clear();
    if (last) localStorage.setItem(LAST_QUERY_KEY, last);
    TestBed.configureTestingModule({
      providers: [
        provideRouter([{ path: 'gantt', component: GanttPage }], withComponentInputBinding()),
        provideApi(),
        provideHttpClientTesting(),
        provideI18nTesting(),
        provideMaterialDefaults(),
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
    return { http, settle, answered, page, text, texts, field, click };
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
    expect(page().querySelector('[role="table"]')?.getAttribute('aria-rowcount')).toBe('7');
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
    const checked = () => page().querySelector('mat-button-toggle.mat-button-toggle-checked')?.textContent?.trim();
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
});
