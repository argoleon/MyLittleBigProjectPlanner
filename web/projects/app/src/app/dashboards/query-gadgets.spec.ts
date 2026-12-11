/**
 * Tests of the gadgets fed by a query (L14-US02), the API mocked at the
 * HTTP level and the real translations:
 * - the filter results: the columns chosen, a page at a time with the
 *   cursors of the search, the whole list in the search, none, a failure;
 * - the counter: the total in large figures opening the search (the saved
 *   filter it follows, else its query), a failure;
 * - the chart: the counts per value with their labels, "Others", the status
 *   colors, the table view, none, a failure;
 * - each read again when its `refresh` is bumped; accessibility.
 */
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { Type } from '@angular/core';
import { ComponentFixture, TestBed } from '@angular/core/testing';
import { provideRouter } from '@angular/router';
import { Counts, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { ChartGadget } from './chart-gadget';
import { CounterGadget } from './counter-gadget';
import { ChartSettings, ListSettings } from './dashboard-layout';
import { FilterResultsGadget } from './filter-results-gadget';

const QUERY = 'project = PLAT ORDER BY updated DESC';

function ticket(n: number) {
  return {
    id: `i${n}`,
    key: `PLAT-${n}`,
    late: false,
    summary: `Ticket ${n}`,
    status: { key: 'todo', label: 'To do', category: 'todo' },
    assignee: n % 2 ? { accountId: 'a1', name: 'Ana Silva' } : null,
    dueDate: '2026-12-24',
  };
}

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
    request.flush(body, { status, statusText: status < 400 ? 'OK' : 'Error' });
    await settle();
    return request;
  };
  const page = () => fixture.nativeElement as HTMLElement;
  const texts = (selector: string) => Array.from(page().querySelectorAll(selector)).map((e) => e.textContent?.replace(/\s+/g, ' ').trim());
  /** The cells of the rows `selector`, joined by a space. */
  const rows = (selector: string) =>
    Array.from(page().querySelectorAll(selector)).map((r) =>
      Array.from(r.querySelectorAll('th, td'))
        .map((c) => c.textContent?.trim())
        .join(' '),
    );
  const click = async (selector: string) => {
    page().querySelector<HTMLElement>(selector)!.click();
    await settle();
  };
  return { http, fixture, page, texts, rows, click, next, answer, settle };
}

const FAILURE = { code: 'internal', status: 500, title: 'Error' };

afterEach(() => TestBed.inject(HttpTestingController).match(() => true));

describe('the filter results gadget', () => {
  const settings: ListSettings = { query: QUERY, columns: ['key', 'summary', 'status', 'assignee', 'dueDate'], pageSize: 2 };
  const inputs = { query: QUERY, settings, title: 'Platform tickets' };

  it('lists the tickets in the columns chosen, a page at a time', async () => {
    const { page, texts, click, answer, fixture } = await render(FilterResultsGadget, inputs);
    const first = await answer('/api/v1/search', { items: [ticket(1), ticket(2)], nextCursor: 'c2', total: 3 });
    expect(first.request.body).toEqual({
      query: QUERY,
      limit: 2,
      cursor: null,
      fields: ['id', 'key', 'late', 'summary', 'status', 'assignee', 'dueDate'],
    });
    expect(texts('th')).toEqual(['Key', 'Summary', 'Status', 'Assignee', 'Due']);
    expect(texts('tr.mat-mdc-row')[0]).toBe('PLAT-1 Ticket 1 Status: To do Ana Silva Dec 24, 2026');
    expect(page().querySelector('td.key a')?.getAttribute('href')).toBe('/issues/PLAT-1');
    expect(page().querySelector('table')?.getAttribute('aria-label')).toBe('Platform tickets');
    expect(texts('.range')).toEqual(['1–2 of 3']);
    expect(page().querySelector<HTMLButtonElement>('button.previous')?.disabled).toBe(true);
    const all = new URL(page().querySelector('a.all')?.getAttribute('href') ?? '', 'http://localhost');
    expect([all.pathname, all.searchParams.get('q')]).toEqual(['/search', QUERY]);
    expect(await axeViolations(page())).toEqual([]);

    await click('button.next');
    const second = await answer('/api/v1/search', { items: [ticket(3)], nextCursor: null, total: null });
    expect(second.request.body.cursor).toBe('c2');
    expect(texts('td.key')).toEqual(['PLAT-3']);
    expect(texts('.range')).toEqual(['3–3 of 3']);
    expect(page().querySelector<HTMLButtonElement>('button.next')?.disabled).toBe(true);

    await click('button.previous');
    const back = await answer('/api/v1/search', { items: [ticket(1), ticket(2)], nextCursor: 'c2', total: 3 });
    expect(back.request.body.cursor).toBeNull();

    // Tickets changed: the page shown is read again.
    fixture.componentRef.setInput('refresh', 1);
    const again = await answer('/api/v1/search', { items: [ticket(2)], nextCursor: null, total: 1 });
    expect(again.request.body.cursor).toBeNull();
    expect(texts('.range')).toEqual(['1–1 of 1']);
  });

  it('opens its saved filter in the search', async () => {
    const { page, answer } = await render(FilterResultsGadget, { ...inputs, settings: { ...settings, query: undefined, filterId: 'f1' } });
    await answer('/api/v1/search', { items: [ticket(1)], nextCursor: null, total: 1 });
    const all = new URL(page().querySelector('a.all')?.getAttribute('href') ?? '', 'http://localhost');
    expect([all.pathname, all.searchParams.get('filter'), all.searchParams.get('q')]).toEqual(['/search', 'f1', null]);
  });

  it('says when no ticket matches, and when they cannot be read', async () => {
    const empty = await render(FilterResultsGadget, inputs);
    await empty.answer('/api/v1/search', { items: [], nextCursor: null, total: 0 });
    expect(empty.texts('.empty')).toEqual(['No ticket matches.']);
    expect(empty.page().querySelector('table')).toBeNull();
    TestBed.resetTestingModule();
    const failed = await render(FilterResultsGadget, inputs);
    await failed.answer('/api/v1/search', FAILURE, 500);
    expect(failed.page().querySelector('ui-error-state')).not.toBeNull();
  });
});

describe('the counter gadget', () => {
  it('shows the count in large figures, opening the tickets in the search, and counts again', async () => {
    const { page, answer, fixture } = await render(CounterGadget, { query: QUERY, source: { query: QUERY } });
    const count = await answer('/api/v1/search', { items: [ticket(1)], nextCursor: 'c', total: 1284 });
    expect(count.request.body).toEqual({ query: QUERY, limit: 1, fields: ['id'] });
    const value = page().querySelector('a.value')!;
    expect(value.textContent?.trim()).toBe('1,284');
    expect(value.getAttribute('aria-label')).toBe('1,284 tickets: open in the search');
    const href = new URL(value.getAttribute('href') ?? '', 'http://localhost');
    expect([href.pathname, href.searchParams.get('q')]).toEqual(['/search', QUERY]);
    expect(await axeViolations(page())).toEqual([]);

    fixture.componentRef.setInput('refresh', 1);
    await answer('/api/v1/search', { items: [], nextCursor: null, total: 0 });
    expect(page().querySelector('a.value')?.textContent?.trim()).toBe('0');
  });

  it('names the saved filter it follows and opens it', async () => {
    const { page, texts, answer } = await render(CounterGadget, {
      query: 'type = bug',
      source: { filterId: 'f1' },
      filterName: 'Late bugs',
    });
    await answer('/api/v1/search', { items: [], nextCursor: null, total: 7 });
    expect(texts('.source')).toEqual(['Late bugs']);
    const href = new URL(page().querySelector('a.value')?.getAttribute('href') ?? '', 'http://localhost');
    expect(href.searchParams.get('filter')).toBe('f1');
  });

  it('tells when the tickets cannot be counted', async () => {
    const { page, answer } = await render(CounterGadget, { query: QUERY, source: { query: QUERY } });
    await answer('/api/v1/search', FAILURE, 500);
    expect(page().querySelector('ui-error-state')).not.toBeNull();
  });
});

describe('the chart gadget', () => {
  const settings: ChartSettings = { query: QUERY, chart: 'bar', groupBy: { field: 'status' }, limit: 5 };
  const inputs = { query: QUERY, settings, title: 'Tickets by status' };
  const COUNTS: Counts = {
    field: 'status',
    period: null,
    width: null,
    ordered: true,
    total: 40,
    others: 4,
    buckets: [
      { value: 'todo', label: 'To do', count: 22, category: 'todo' },
      { value: 'in_review', label: 'In review', count: 11, category: 'in_progress' },
      { value: 'done', label: 'Done', count: 3, category: 'done' },
    ],
  };

  it('counts the tickets per value, the rest as Others, and shows the same counts as a table', async () => {
    const { page, texts, rows, click, answer, fixture } = await render(ChartGadget, inputs);
    const counted = await answer('/api/v1/search/aggregate', COUNTS);
    expect(counted.request.body).toEqual({ query: QUERY, groupBy: { field: 'status' }, limit: 5 });
    expect(texts('.bars .label')).toEqual(['To do', 'In review', 'Done', 'Others']);
    expect(texts('.bars .count')).toEqual(['22', '11', '3', '4']);
    const fills = Array.from(page().querySelectorAll<SVGElement>('.fill')).map((f) => f.style.fill);
    expect(fills).toEqual(['var(--app-status-todo-bar)', 'var(--app-status-progress-bar)', 'var(--app-status-done-bar)', 'var(--app-chart-others)']);
    expect(page().querySelector('.chart')?.getAttribute('aria-label')).toBe('Tickets by status: To do 22, In review 11, Done 3, Others 4');
    expect(await axeViolations(page())).toEqual([]);

    const toggle = page().querySelector('button.view-toggle')!;
    expect([toggle.getAttribute('aria-label'), toggle.getAttribute('aria-pressed')]).toEqual(['Show as a table', 'false']);
    await click('button.view-toggle');
    expect(page().querySelector('.chart')).toBeNull();
    expect(texts('caption')).toEqual(['Tickets by status']);
    expect(texts('thead th')).toEqual(['Status', 'Tickets']);
    expect(rows('tbody tr')).toEqual(['To do 22', 'In review 11', 'Done 3', 'Others 4']);
    expect(page().querySelector('button.view-toggle')?.getAttribute('aria-pressed')).toBe('true');
    expect(await axeViolations(page())).toEqual([]);

    fixture.componentRef.setInput('refresh', 1);
    await answer('/api/v1/search/aggregate', { ...COUNTS, others: 0 });
    expect(rows('tbody tr')).toEqual(['To do 22', 'In review 11', 'Done 3']);
  });

  it('draws a ring, and names periods of dates', async () => {
    const { page, texts, answer } = await render(ChartGadget, {
      ...inputs,
      title: 'Created per week',
      settings: { ...settings, chart: 'pie', groupBy: { field: 'created', period: 'week' } },
    });
    await answer('/api/v1/search/aggregate', {
      field: 'created',
      period: 'week',
      width: null,
      ordered: true,
      total: 5,
      others: 0,
      buckets: [
        { value: '2026-11-30', label: '2026-11-30', count: 2, category: null },
        { value: '2026-12-07', label: '2026-12-07', count: 3, category: null },
      ],
    });
    expect(page().querySelectorAll('.ring .arc').length).toBe(2);
    expect(texts('.legend .label')).toEqual(['Week of Nov 30, 2026', 'Week of Dec 7, 2026']);
    expect(await axeViolations(page())).toEqual([]);
  });

  it('says when no ticket matches, and when they cannot be counted', async () => {
    const empty = await render(ChartGadget, inputs);
    await empty.answer('/api/v1/search/aggregate', { ...COUNTS, total: 0, others: 0, buckets: [] });
    expect(empty.texts('.empty')).toEqual(['No ticket matches.']);
    TestBed.resetTestingModule();
    const failed = await render(ChartGadget, inputs);
    await failed.answer('/api/v1/search/aggregate', FAILURE, 500);
    expect(failed.page().querySelector('ui-error-state')).not.toBeNull();
  });
});
