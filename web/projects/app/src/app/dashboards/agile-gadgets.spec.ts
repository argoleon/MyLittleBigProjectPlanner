/**
 * Tests of the agile and workload gadgets (L14-US03), the API mocked at the
 * HTTP level and the real translations:
 * - the burndown: the board's active sprint, its chart and its days as a
 *   table, the link to the board's reports, the key figure when small, no
 *   active sprint (no burndown asked), a failure, read again on `refresh`;
 * - the workload mini-heatmap: the team over N weeks from this week, the
 *   rates colored by level, overloads, busy time on tickets the reader does
 *   not see told without detail, the averages, the link to the full
 *   heatmap, the key figures when small with the table one click away, an
 *   empty team, read again on `refresh` and when others change the
 *   workload;
 * - accessibility of both.
 */
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { Type } from '@angular/core';
import { ComponentFixture, TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { Subject } from 'rxjs';
import {
  Burndown,
  GadgetBoard,
  GadgetTeam,
  Heatmap,
  Realtime,
  RealtimeEvent,
  Sprint,
  addDays,
  mondayOf,
  provideApi,
  provideMaterialDefaults,
  toLocalDate,
} from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { WORKLOAD_REFRESH_MS } from '../workload/workload-refresh';
import { BurndownGadget } from './burndown-gadget';
import { WorkloadHeatmapGadget } from './workload-heatmap-gadget';

const BOARD: GadgetBoard = { id: 'b1', name: 'Platform sprints', estimation: 'points' };
const TEAM: GadgetTeam = { id: 't1', name: 'Platform' };

function sprint(id: string, name: string, state: Sprint['state']): Sprint {
  return { id, boardId: 'b1', boardName: 'Platform sprints', name, state, startDate: '2026-11-09', endDate: '2026-11-13', version: 2 };
}

const ACTIVE = sprint('sp24', 'Sprint 24', 'active');
const NEXT = sprint('sp25', 'Sprint 25', 'future');

const BURNDOWN: Burndown = {
  sprint: ACTIVE,
  estimation: 'points',
  start: 34,
  days: ['2026-11-09', '2026-11-10', '2026-11-11', '2026-11-12', '2026-11-13'].map((date, i) => ({
    date,
    working: true,
    ideal: [27.2, 20.4, 13.6, 6.8, 0][i],
    remaining: [30, 26, 20, null, null][i],
    added: 0,
    removed: 0,
    completed: 0,
  })),
};

/** Camille overloaded then partly on tickets the reader does not see; a provisional, then absent, generic resource. */
const HEATMAP: Heatmap = {
  scale: 'week',
  periods: [
    { start: '2026-11-16', end: '2026-11-22' },
    { start: '2026-11-23', end: '2026-11-29' },
  ],
  rows: [
    {
      resource: { id: 'r1', kind: 'person', displayName: 'Camille Martin', jobTitle: 'Dev back', linked: true },
      load: [2352, 1050],
      provisional: [0, 0],
      hidden: [0, 600],
      capacity: [2100, 2100],
      scheduled: [2100, 2100],
    },
    {
      resource: { id: 'r2', kind: 'generic', displayName: 'Rust developer', linked: false },
      load: [840, 0],
      provisional: [840, 0],
      hidden: [0, 0],
      capacity: [2100, 0],
      scheduled: [2100, 2100],
    },
  ],
  tolerancePercent: 0,
  includeProvisional: true,
};

async function render<T>(component: Type<T>, inputs: Record<string, unknown>) {
  TestBed.configureTestingModule({
    providers: [provideRouter([]), provideApi(), provideHttpClientTesting(), provideI18nTesting(), provideMaterialDefaults()],
  });
  const http = TestBed.inject(HttpTestingController);
  const fixture: ComponentFixture<T> = TestBed.createComponent(component);
  for (const [name, value] of Object.entries(inputs)) fixture.componentRef.setInput(name, value);
  document.body.appendChild(fixture.nativeElement);
  const settle = async () => {
    for (let i = 0; i < 3; i++) {
      await new Promise((resolve) => setTimeout(resolve, 20));
      TestBed.tick();
    }
  };
  const next = async (url: string): Promise<TestRequest> => {
    for (let i = 0; i < 50; i++) {
      const [request] = http.match((r) => r.url === url);
      if (request) return request;
      await new Promise((resolve) => setTimeout(resolve, 20));
      TestBed.tick();
    }
    throw new Error(`no request to ${url}`);
  };
  const answer = async (url: string, body: object, status = 200) => {
    const request = await next(url);
    request.flush(body, { status, statusText: status < 400 ? 'OK' : 'Error', headers: status >= 400 ? { 'content-type': 'application/problem+json' } : {} });
    await settle();
    return request;
  };
  const page = () => fixture.nativeElement as HTMLElement;
  const text = (selector: string) => page().querySelector(selector)?.textContent?.replace(/\s+/g, ' ').trim();
  /** The visible text of the cells of the rows `selector`, joined by a space. */
  const rows = (selector: string) =>
    Array.from(page().querySelectorAll(selector)).map((r) =>
      Array.from(r.querySelectorAll('th, td'))
        .map((c) =>
          Array.from(c.childNodes)
            .filter((n) => n.nodeType !== Node.COMMENT_NODE && !(n instanceof HTMLElement && n.classList.contains('cdk-visually-hidden')))
            .map((n) => n.textContent?.trim())
            .filter(Boolean)
            .join(' '),
        )
        .join(' | '),
    );
  const click = async (selector: string) => {
    page().querySelector<HTMLElement>(selector)!.click();
    await settle();
  };
  return { http, fixture, page, text, rows, click, next, answer, settle };
}

describe('the burndown gadget', () => {
  afterEach(() => {
    TestBed.inject(HttpTestingController).verify();
    document.body.innerHTML = '';
  });

  it("shows the active sprint's burndown, its days as a table, and links to the board's reports", async () => {
    const { page, text, rows, click, answer } = await render(BurndownGadget, { board: BOARD });
    const sprints = await answer('/api/v1/boards/b1/sprints', { items: [ACTIVE, NEXT] });
    expect(sprints.request.params.get('state')).toBe('open');
    await answer('/api/v1/sprints/sp24/burndown', BURNDOWN);

    expect(text('.sprint')).toBe('Sprint 24 · Platform sprints');
    const chart = page().querySelector('ui-burndown-chart svg');
    expect(chart?.getAttribute('aria-label')).toBe('20 pts left on Nov 11, 6.4 pts more than the ideal line.');
    const detail = page().querySelector<HTMLAnchorElement>('a.detail')!;
    expect(detail.getAttribute('href')).toBe('/boards/b1?view=reports');
    expect(detail.getAttribute('aria-label')).toBe('Detail: reports of Platform sprints');

    await click('.view-toggle');
    expect(page().querySelector('.view-toggle')?.getAttribute('aria-pressed')).toBe('true');
    expect(text('ui-burndown-chart caption')).toBe('Burndown of Sprint 24');
    expect(rows('ui-burndown-chart tbody tr')).toEqual([
      'Nov 9 | 30 pts | 27.2 pts',
      'Nov 10 | 26 pts | 20.4 pts',
      'Nov 11 | 20 pts | 13.6 pts',
      'Nov 12 | – | 6.8 pts',
      'Nov 13 | – | 0 pts',
    ]);
  });

  it('shows what remains of what was committed when small, the table one click away', async () => {
    const { page, text, click, answer } = await render(BurndownGadget, { board: BOARD, compact: true });
    await answer('/api/v1/boards/b1/sprints', { items: [ACTIVE] });
    await answer('/api/v1/sprints/sp24/burndown', BURNDOWN);

    expect(text('.figure .value')).toBe('20 pts');
    expect(text('.figure .context')).toBe('of 34 pts committed · ends Nov 13');
    expect(page().querySelector('ui-burndown-chart')).toBeNull();
    await click('.view-toggle');
    expect(page().querySelectorAll('ui-burndown-chart tbody tr')).toHaveLength(5);
  });

  it('says when the board has no active sprint, linking to the board, without asking for a burndown', async () => {
    const { page, text, answer } = await render(BurndownGadget, { board: BOARD });
    await answer('/api/v1/boards/b1/sprints', { items: [NEXT] });

    expect(text('.empty')).toBe('No active sprint on Platform sprints.');
    expect(page().querySelector('a.open-board')?.getAttribute('href')).toBe('/boards/b1');
    expect(page().querySelector('ui-burndown-chart')).toBeNull();
  });

  it('tells a failure and retries, and reads the burndown again when refreshed', async () => {
    const { fixture, page, click, answer, settle } = await render(BurndownGadget, { board: BOARD });
    await answer('/api/v1/boards/b1/sprints', { code: 'internal', status: 500, title: 'Oops' }, 500);
    expect(page().querySelector('ui-error-state')).not.toBeNull();
    await click('ui-error-state button');
    await answer('/api/v1/boards/b1/sprints', { items: [ACTIVE] });
    await answer('/api/v1/sprints/sp24/burndown', BURNDOWN);
    expect(page().querySelector('ui-burndown-chart')).not.toBeNull();

    fixture.componentRef.setInput('refresh', 1);
    await settle();
    await answer('/api/v1/boards/b1/sprints', { items: [ACTIVE] });
    await answer('/api/v1/sprints/sp24/burndown', { ...BURNDOWN, days: BURNDOWN.days.map((d, i) => (i === 3 ? { ...d, remaining: 12 } : d)) });
    expect(page().querySelector('ui-burndown-chart svg')?.getAttribute('aria-label')).toBe('12 pts left on Nov 12, 5.2 pts more than the ideal line.');
  });

  it('passes the accessibility checks, as a chart and as a table', async () => {
    const { page, click, answer } = await render(BurndownGadget, { board: BOARD });
    await answer('/api/v1/boards/b1/sprints', { items: [ACTIVE] });
    await answer('/api/v1/sprints/sp24/burndown', BURNDOWN);
    expect(await axeViolations(page())).toEqual([]);
    await click('.view-toggle');
    expect(await axeViolations(page())).toEqual([]);
  });
});

describe('the workload mini-heatmap gadget', () => {
  const from = mondayOf(toLocalDate(new Date()));

  afterEach(() => {
    TestBed.inject(HttpTestingController).verify();
    document.body.innerHTML = '';
  });

  it('shows the occupation of the team per week from this one, overloads and busy time told, and links to the full heatmap', async () => {
    const { page, rows, answer } = await render(WorkloadHeatmapGadget, { team: TEAM, weeks: 4 });
    const asked = await answer('/api/v1/workload/heatmap', HEATMAP);
    const params = asked.request.params;
    expect([params.get('scale'), params.get('from'), params.get('to'), params.get('teamId')]).toEqual(['week', from, addDays(from, 27), 't1']);

    expect(rows('table.heatmap thead tr')).toEqual([' | W47 | W48']);
    expect(rows('table.heatmap tbody tr')).toEqual([
      'Camille Martin | 112% | 50% confidential',
      'Rust developer | 40% provisional | Away',
      'Average | 76% | 50%',
    ]);
    const cells = Array.from(page().querySelectorAll('tbody td'));
    expect(cells.map((c) => c.getAttribute('data-level'))).toEqual(['over', 'medium', 'low', 'absent', 'summary', 'summary']);
    expect(cells[0].querySelector('.cdk-visually-hidden')?.textContent).toBe('112%, 39 h 12 min planned for 35 h available, overloaded');
    expect(cells[1].querySelector('.cdk-visually-hidden')?.textContent).toBe(
      '50%, 17 h 30 min planned for 35 h available, including 10 h on tickets you do not see',
    );
    expect(page().querySelector('caption')?.textContent?.trim()).toBe('Workload of Platform by week, in percent of the capacity');
    const full = page().querySelector<HTMLAnchorElement>('a.full')!;
    expect(full.getAttribute('href')).toBe(`/workload/heatmap?scale=week&date=${from}&teamId=t1`);
    expect(full.getAttribute('aria-label')).toBe('Full heatmap of Platform');
    expect(page().querySelector('.view-toggle')).toBeNull();
  });

  it("shows this week's average and the overloads when small, the table one click away", async () => {
    const { page, text, click, answer } = await render(WorkloadHeatmapGadget, { team: TEAM, weeks: 2, compact: true });
    const asked = await answer('/api/v1/workload/heatmap', HEATMAP);
    expect(asked.request.params.get('to')).toBe(addDays(from, 13));

    expect(text('.figure .week')).toBe('W47 · Platform');
    expect(text('.figure .value')).toBe('76%');
    expect(text('.figure .context')).toBe('1 overloads over the period');
    expect(page().querySelector('table')).toBeNull();
    await click('.view-toggle');
    expect(page().querySelectorAll('table.heatmap tbody tr')).toHaveLength(3);
  });

  it('says when the team has no active resource, and reads the load again when refreshed', async () => {
    const { fixture, page, text, answer, settle } = await render(WorkloadHeatmapGadget, { team: TEAM, weeks: 4, compact: true });
    await answer('/api/v1/workload/heatmap', { ...HEATMAP, rows: [] });
    expect(text('.empty')).toBe('Platform has no active resource.');
    expect(page().querySelector('.view-toggle')).toBeNull();

    fixture.componentRef.setInput('refresh', 1);
    await settle();
    await answer('/api/v1/workload/heatmap', { ...HEATMAP, rows: [HEATMAP.rows[1]] });
    expect(text('.figure .value')).toBe('40%');
    expect(text('.figure .context')).toBe('No overload over the period');
  });

  it('follows the workload others change, at most once per interval (L18-US02)', async () => {
    const told = new Subject<RealtimeEvent>();
    TestBed.configureTestingModule({ providers: [{ provide: Realtime, useValue: { events: told } }] });
    const { page, answer, settle, fixture } = await render(WorkloadHeatmapGadget, { team: TEAM, weeks: 4 });
    const http = TestBed.inject(HttpTestingController);
    const reads = () => http.match((r) => r.url === '/api/v1/workload/heatmap');
    await answer('/api/v1/workload/heatmap', HEATMAP);
    const tell = (event: RealtimeEvent) => told.next(event);
    tell({ type: 'workload', from: '2020-01-06', until: '2020-01-12' });
    await settle();
    expect(reads()).toEqual([]);
    tell({ type: 'workload', from, until: from });
    // The page asks too, for the ticket changed with it.
    fixture.componentRef.setInput('refresh', 1);
    await answer('/api/v1/workload/heatmap', { ...HEATMAP, rows: [HEATMAP.rows[0]] });
    expect(page().querySelectorAll('table.heatmap tbody tr')).toHaveLength(2);
    await settle();
    expect(reads()).toEqual([]);
    await new Promise((resolve) => setTimeout(resolve, WORKLOAD_REFRESH_MS));
    await answer('/api/v1/workload/heatmap', HEATMAP);
    expect(page().querySelectorAll('table.heatmap tbody tr')).toHaveLength(3);
  }, 15_000);

  it('tells a failure and retries', async () => {
    const { page, click, answer } = await render(WorkloadHeatmapGadget, { team: TEAM, weeks: 4 });
    await answer('/api/v1/workload/heatmap', { code: 'internal', status: 500, title: 'Oops' }, 500);
    expect(page().querySelector('ui-error-state')).not.toBeNull();
    await click('ui-error-state button');
    await answer('/api/v1/workload/heatmap', HEATMAP);
    expect(page().querySelectorAll('table.heatmap tbody tr')).toHaveLength(3);
  });

  it('passes the accessibility checks', async () => {
    const { page, answer } = await render(WorkloadHeatmapGadget, { team: TEAM, weeks: 4 });
    await answer('/api/v1/workload/heatmap', HEATMAP);
    expect(await axeViolations(page())).toEqual([]);
  });
});
